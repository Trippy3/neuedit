//! Saving a document: in its original shape, and never over another program's changes
//! without asking.

use gpui_kit::*;
use ne_core::disk::{self, Expected, SaveError, Stamp};
use ne_core::document;

use super::{DocumentView, file_name};
use crate::actions::Save;

impl DocumentView {
    pub(super) fn save(&mut self, _: &Save, window: &mut Window, cx: &mut Context<Self>) {
        if !self.dirty {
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
            Err(error) => self.report(&error.to_string(), window, cx),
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
        let what = if now.is_some() { "変更" } else { "削除" };
        let message = format!(
            "ほかのプログラムが {} を{what}しました。上書きしますか？",
            file_name(&self.path)
        );
        let answers = [
            PromptButton::new("上書きする"),
            PromptButton::Cancel("キャンセル".into()),
        ];
        let answer = self.ask(PromptLevel::Warning, &message, &answers, window, cx);
        let expected = now.map_or(Expected::Missing, Expected::Unchanged);
        cx.spawn_in(window, async move |this, cx| {
            if answer.await == Some(0) {
                this.update_in(cx, |this, window, cx| {
                    this.save_expecting(expected, window, cx)
                })
                .ok();
            }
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
        opened.stamp = disk::save(&self.path, &bytes, expected)?;
        opened.text = text;
        if let (Some(webview), Some(url)) = (&self.webview, &self.html_url) {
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
