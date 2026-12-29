//! Saving a document: in its original shape, and never over another program's changes
//! without asking.

use gpui_kit::*;
use ne_core::access::Access;
use ne_core::disk::{self, Expected, SaveError, Stamp};
use ne_core::document;
use ne_core::kind::FileKind;

use super::target::Agreed;
use super::{DiskStatus, DocumentView, file_name, target};
use crate::actions::Save;

impl DocumentView {
    pub(crate) fn save(&mut self, _: &Save, window: &mut Window, cx: &mut Context<Self>) {
        // Text being composed is no edit yet. Should it be cancelled, the editor sends no change
        // event: it would stay in the file, with nothing left to save. Elsewhere than on macOS,
        // where the menu saves, the input method has the key.
        if cfg!(target_os = "macos") && self.is_composing(cx) {
            return;
        }
        if self.path().is_none() {
            self.save_elsewhere(window, cx).detach();
            return;
        }
        // There is nothing in a picture to save, not even to make a deleted one again.
        if self.kind == FileKind::Picture {
            return;
        }
        // An unedited file another program deleted is saved too: that makes it again.
        if !self.dirty && self.disk != DiskStatus::Deleted {
            return;
        }
        if !self.leads_elsewhere() {
            self.save_unless_changed(window, cx);
            return;
        }
        cx.spawn_in(window, async move |this, cx| {
            let agreed = Self::agree_on_file(&this, cx).await;
            let _ = this.update_in(cx, |this, window, cx| match agreed {
                Agreed::Stays => {}
                Agreed::AsKnown => this.save_unless_changed(window, cx),
                Agreed::Over(expected) => this.save_expecting(expected, window, cx),
                Agreed::Discard => this.discard_and_reload(window, cx),
            });
        })
        .detach();
    }

    fn save_unless_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(expected) = self.expected_on_disk() {
            self.save_expecting(expected, window, cx);
        }
    }

    /// The file on disk as last read or saved.
    pub(super) fn expected_on_disk(&self) -> Option<Expected> {
        self.opened
            .as_ref()
            .ok()
            .map(|opened| Expected::Unchanged(opened.stamp))
    }

    pub(super) fn save_expecting(
        &mut self,
        expected: Expected,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.write(expected, window, cx) {
            Ok(()) => {}
            Err(SaveError::Changed { now }) => self.confirm_overwrite(now, window, cx),
            Err(error) => self.report(&save_error_message(&error), window, cx),
        }
    }

    /// Ask whether to overwrite what another program wrote. If the file changes again
    /// while the user decides, the save is refused again and the question asked again.
    fn confirm_overwrite(
        &mut self,
        now: Option<Stamp>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = self.name();
        // Overwriting loses the other program's changes and discarding loses the user's:
        // no `Ok` button, so the prompt opens on cancel and Enter alone loses nothing.
        let path = self.shown_path();
        let (message, detail, answers) = match now {
            Some(_) => (
                format!("ほかのプログラムが {name} を変更しました。上書きしますか？"),
                format!(
                    "{path}\n\n上書きすると、ほかのプログラムの変更は失われます。編集を破棄すると、ファイルを読み直し、未保存の編集は失われます。"
                ),
                vec![
                    PromptButton::new("上書き"),
                    PromptButton::new("編集を破棄"),
                    PromptButton::cancel("キャンセル"),
                ],
            ),
            None => (
                format!(
                    "ほかのプログラムが {name} を削除しました。保存して、ファイルを作り直しますか？"
                ),
                path,
                vec![PromptButton::ok("保存"), PromptButton::cancel("キャンセル")],
            ),
        };
        let answer = self.ask(
            PromptLevel::Warning,
            &message,
            Some(&detail),
            &answers,
            window,
            cx,
        );
        let expected = now.map_or(Expected::Missing, Expected::Unchanged);
        let can_reload = now.is_some();
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            this.update_in(cx, |this, window, cx| match answer {
                Some(0) => this.save_expecting(expected, window, cx),
                Some(1) if can_reload => this.discard_and_reload(window, cx),
                _ => {}
            })
            .ok();
        })
        .detach();
    }

    /// Save the editor's text in the file's original shape, if the file on disk is as
    /// `expected`.
    pub(super) fn write(
        &mut self,
        expected: Expected,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), SaveError> {
        let not_open = || SaveError::Io(std::io::Error::other("ファイルを開けていません"));
        let text = self.current_text(cx).ok_or_else(not_open)?;
        let path = self.path().ok_or_else(not_open)?.to_path_buf();
        let Ok(opened) = &mut self.opened else {
            return Err(not_open());
        };
        let bytes = document::encode(&text, opened.format);
        // If it is not settled which, it is where the path leads (`agree_on_file`).
        let file = opened.file.get_or_insert_with(|| disk::identity(&path));
        let access = Access::OwnerOnly;
        let saved = target::write(&path, file, self.kind, &bytes, expected, access)?;
        opened.stamp = saved.stamp;
        opened.rights = saved.rights;
        opened.text = text;
        self.page_is_of(bytes);
        self.refresh_counts(cx);
        self.now_in_sync(cx);
        // The page shows what was saved: made again from the new file if the link has
        // moved on, else reloaded, which (unlike loading the URL again) keeps the scroll
        // position. A hidden page is reloaded when it is shown.
        self.page_shows_disk(true, window, cx);
        self.set_dirty(false, window, cx);
        Ok(())
    }

    /// The page is to show `bytes`, which are those of the document and were just saved.
    pub(super) fn page_is_of(&mut self, bytes: Vec<u8>) {
        if self.kind == FileKind::Svg {
            // It is also looked through, and measured, anew.
            if let Ok(opened) = &self.opened {
                let text = opened.text.clone();
                self.draw_svg_of(&text);
            }
        } else if let Some(page) = &self.page {
            page.set(bytes);
        }
    }

    pub(super) fn report(&mut self, message: &str, window: &mut Window, cx: &mut Context<Self>) {
        let answers = [PromptButton::Ok("OK".into())];
        self.ask(PromptLevel::Critical, message, None, &answers, window, cx)
            .detach();
    }

    /// Report `message` over this document's tab (`ask_over_tab`).
    pub(super) fn report_over_tab(
        &mut self,
        message: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let answers = [PromptButton::Ok("OK".into())];
        self.ask_over_tab(PromptLevel::Critical, message, None, &answers, window, cx)
            .detach();
    }
}

/// What to tell the user about a failed save.
pub(super) fn save_error_message(error: &SaveError) -> String {
    match error {
        SaveError::NotAllowed(file) => format!(
            "リンク先の {} は HTML ファイルではないため、保存できません。リンク先を確認してください。",
            file_name(file)
        ),
        error => error.to_string(),
    }
}
