//! Closing a document's tab: unsaved edits are saved, dropped or kept, as the user says.

use futures::channel::oneshot;
use gpui_kit::*;

use super::{DocumentView, file_name, save};

impl DocumentView {
    /// Ask whether the tab may close. Resolves `true` right away without unsaved edits;
    /// otherwise after the user chose to save (and saving worked) or to discard them.
    pub fn confirm_close(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> oneshot::Receiver<bool> {
        let (decided, decision) = oneshot::channel();
        if !self.dirty {
            let _ = decided.send(true);
            return decision;
        }
        let message = format!(
            "{} は変更されています。保存しますか？",
            file_name(&self.path)
        );
        let answers = [
            PromptButton::new("保存して閉じる"),
            PromptButton::new("保存しないで閉じる"),
            PromptButton::Cancel("キャンセル".into()),
        ];
        let answer = self.ask(PromptLevel::Warning, &message, &answers, window, cx);
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let close = this
                .update_in(cx, |this, window, cx| match answer {
                    Some(0) => this.save_before_close(window, cx),
                    Some(1) => true,
                    _ => false,
                })
                .unwrap_or(false);
            let _ = decided.send(close);
        })
        .detach();
        decision
    }

    fn save_before_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        // Asked only about unsaved edits: with nothing to save them against, they stay.
        let Some(expected) = self.expected_on_disk() else {
            self.report("保存できないので、閉じませんでした。", window, cx);
            return false;
        };
        match self.write(expected, window, cx) {
            Ok(()) => true,
            Err(error) => {
                self.report(
                    &format!(
                        "保存できなかったので、閉じませんでした。{}",
                        save::save_error_message(&error)
                    ),
                    window,
                    cx,
                );
                false
            }
        }
    }
}
