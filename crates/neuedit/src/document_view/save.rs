//! Saving a document: in its original shape, and never over another program's changes
//! without asking.

use gpui_kit::*;
use ne_core::disk::{self, Expected, SaveError, Stamp};
use ne_core::document;

use super::{DiskStatus, DocumentView, file_name, may_hold};
use crate::actions::Save;

impl DocumentView {
    pub(super) fn save(&mut self, _: &Save, window: &mut Window, cx: &mut Context<Self>) {
        // An unedited file another program deleted is saved too: that makes it again.
        if !self.dirty && self.disk != DiskStatus::Deleted {
            return;
        }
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

    fn save_expecting(&mut self, expected: Expected, window: &mut Window, cx: &mut Context<Self>) {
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
        let name = file_name(&self.path);
        let (message, answers) = match now {
            Some(_) => (
                format!(
                    "ほかのプログラムが {name} を変更しました。上書きすると、その変更は失われます。"
                ),
                vec![
                    PromptButton::new("上書きする"),
                    PromptButton::new("編集を捨てて読み直す"),
                    PromptButton::Cancel("キャンセル".into()),
                ],
            ),
            None => (
                format!("ほかのプログラムが {name} を削除しました。保存して作り直しますか？"),
                vec![
                    PromptButton::new("保存する"),
                    PromptButton::Cancel("キャンセル".into()),
                ],
            ),
        };
        let answer = self.ask(PromptLevel::Warning, &message, &answers, window, cx);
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
        let Ok(opened) = &mut self.opened else {
            return Err(not_open());
        };
        let bytes = document::encode(&text, opened.format);
        // Asked about the file the save writes, wherever the link leads by now.
        let kind = self.kind;
        opened.stamp = disk::save_if(&self.path, &bytes, expected, |file| may_hold(kind, file))?;
        opened.text = text;
        if let Some(page) = &self.page {
            page.set(bytes);
        }
        self.now_in_sync(cx);
        if self.preview_from.as_ref() != Some(&self.identity) {
            // Saved through a link that has moved on: the page is made from the new file.
            self.page_shows_disk(false, window, cx);
        } else if let (Some(webview), Some(url)) = (&self.webview, &self.html_url) {
            let url = url.clone();
            webview.update(cx, |webview, _| webview.load_url(&url));
        }
        self.set_dirty(false, window, cx);
        Ok(())
    }

    pub(super) fn report(&mut self, message: &str, window: &mut Window, cx: &mut Context<Self>) {
        let answers = [PromptButton::Ok("OK".into())];
        self.ask(PromptLevel::Critical, message, &answers, window, cx)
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
