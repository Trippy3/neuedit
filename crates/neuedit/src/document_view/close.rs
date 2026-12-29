//! Closing a document's tab: unsaved edits are saved, dropped or kept, as the user says.

use futures::channel::oneshot;
use gpui_kit::*;

use ne_core::disk::{Expected, SaveError, Stamp};

use super::target::Agreed;
use super::{DocumentEvent, DocumentView, save};

/// What not saving costs, said under the question.
pub const LOST_UNLESS_SAVED: &str = "保存しないと、変更は失われます。";

/// What was decided about a document that is to close.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Closing {
    Stays,
    /// What it held then is saved. It may have been edited since.
    Saved,
    /// Its edits are to be lost, as many as there were then (`DocumentView::edits`).
    Dropped(u64),
}

impl Closing {
    fn saved(saved: bool) -> Self {
        if saved { Self::Saved } else { Self::Stays }
    }
}

impl DocumentView {
    /// Ask whether the tab may close. Resolves `true` right away without unsaved edits;
    /// otherwise after the user chose to save (and saving worked) or to discard them.
    pub fn confirm_close(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> oneshot::Receiver<Closing> {
        let (decided, decision) = oneshot::channel();
        if !self.dirty {
            let _ = decided.send(Closing::Saved);
            return decision;
        }
        // Asked as the tab closes, so the answers need not say "close" (VS Code, macOS).
        let message = match self.path() {
            Some(_) => format!("{} に加えた変更を保存しますか？", self.name()),
            None => format!("{} を保存しますか？", self.name()),
        };
        // An unselected tab's file is not on screen: the path tells which file it is
        // (another tab may have the same name).
        let detail = if self.active || self.path().is_none() {
            LOST_UNLESS_SAVED.to_string()
        } else {
            format!("{}\n\n{LOST_UNLESS_SAVED}", self.shown_path())
        };
        let answers = [
            PromptButton::ok("保存"),
            PromptButton::new("保存しない"),
            PromptButton::cancel("キャンセル"),
        ];
        let answer = self.ask(
            PromptLevel::Warning,
            &message,
            Some(&detail),
            &answers,
            window,
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let close = match answer.await {
                Some(0) => {
                    match this.update_in(cx, |this, window, cx| this.save_for_close(window, cx)) {
                        Ok(saved) => saved.await.unwrap_or(Closing::Stays),
                        Err(_) => Closing::Stays,
                    }
                }
                Some(1) => this
                    .read_with(cx, |this, _| Closing::Dropped(this.edits()))
                    .unwrap_or(Closing::Stays),
                _ => Closing::Stays,
            };
            let _ = decided.send(close);
        })
        .detach();
        decision
    }

    /// Save the unsaved edits so the tab may close; the user has chosen to save. They may still
    /// drop the edits, once told that another program changed the file. The tab stays if saving
    /// failed, which is said, or the user cancelled.
    pub fn save_for_close(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> oneshot::Receiver<Closing> {
        let (decided, decision) = oneshot::channel();
        if self.path().is_none() {
            cx.emit(DocumentEvent::Show);
            let saved = self.save_elsewhere(window, cx);
            cx.spawn(async move |_, _| {
                let _ = decided.send(Closing::saved(saved.await));
            })
            .detach();
            return decision;
        }
        if self.leads_elsewhere() {
            cx.spawn_in(window, async move |this, cx| {
                let agreed = Self::agree_on_file(&this, cx).await;
                let closing = this.update_in(cx, |this, window, cx| match agreed {
                    Agreed::Stays => Err(Closing::Stays),
                    Agreed::AsKnown => Ok(this.save_for_close(window, cx)),
                    Agreed::Over(expected) => {
                        Err(Closing::saved(this.write_or_report(expected, window, cx)))
                    }
                    Agreed::Discard => Err(Closing::Dropped(this.edits())),
                });
                let closing = match closing {
                    Ok(Ok(saved)) => saved.await.unwrap_or(Closing::Stays),
                    Ok(Err(closing)) => closing,
                    Err(_) => Closing::Stays,
                };
                let _ = decided.send(closing);
            })
            .detach();
            return decision;
        }
        // Asked only about unsaved edits: with nothing to save them against, they stay.
        let Some(expected) = self.expected_on_disk() else {
            self.report_over_tab("保存できないので、閉じませんでした。", window, cx);
            let _ = decided.send(Closing::Stays);
            return decision;
        };
        match self.write(expected, window, cx) {
            Ok(()) => {
                let _ = decided.send(Closing::Saved);
            }
            // Deleted meanwhile: saving makes it again, which is what the user chose.
            Err(SaveError::Changed { now: None }) => {
                let saved = self.write_or_report(Expected::Missing, window, cx);
                let _ = decided.send(Closing::saved(saved));
            }
            Err(SaveError::Changed { now: Some(now) }) => {
                self.confirm_overwrite_on_close(now, decided, window, cx)
            }
            Err(error) => {
                self.report_unsaved(&error, window, cx);
                let _ = decided.send(Closing::Stays);
            }
        }
        decision
    }

    /// Another program changed the file: overwrite it and close, or close without saving.
    /// The prompt opens on cancel, as when saving (no `Ok` button): both lose something.
    fn confirm_overwrite_on_close(
        &mut self,
        now: Stamp,
        decided: oneshot::Sender<Closing>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let message = format!(
            "ほかのプログラムが {} を変更しました。上書きしますか？",
            self.name()
        );
        let detail = format!(
            "{}\n\n上書きすると、ほかのプログラムの変更は失われます。編集を破棄すると、このタブで加えた編集は失われます。",
            self.shown_path()
        );
        let answers = [
            PromptButton::new("上書き"),
            PromptButton::new("編集を破棄"),
            PromptButton::cancel("キャンセル"),
        ];
        let answer = self.ask_over_tab(
            PromptLevel::Warning,
            &message,
            Some(&detail),
            &answers,
            window,
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let close = this
                .update_in(cx, |this, window, cx| match answer {
                    Some(0) => {
                        Closing::saved(this.write_or_report(Expected::Unchanged(now), window, cx))
                    }
                    Some(1) => Closing::Dropped(this.edits()),
                    _ => Closing::Stays,
                })
                .unwrap_or(Closing::Stays);
            let _ = decided.send(close);
        })
        .detach();
    }

    /// Save as `expected`; on failure, say why and keep the tab.
    fn write_or_report(
        &mut self,
        expected: Expected,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match self.write(expected, window, cx) {
            Ok(()) => true,
            Err(error) => {
                self.report_unsaved(&error, window, cx);
                false
            }
        }
    }

    fn report_unsaved(&mut self, error: &SaveError, window: &mut Window, cx: &mut Context<Self>) {
        self.report_over_tab(
            &format!(
                "保存できなかったので、閉じませんでした。{}",
                save::save_error_message(error)
            ),
            window,
            cx,
        );
    }
}
