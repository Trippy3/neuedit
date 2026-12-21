//! Neu Edit's in-window prompts ("save changes?"). X11 has no native dialog, and GPUI's
//! fallback answers only to clicks; this one follows the theme and the keyboard. The
//! `Ok` button, if there is one, is the default: it is selected when the prompt opens,
//! so Enter presses it. A prompt without one (where every answer loses something) has
//! nothing selected, and Enter does nothing until Tab or an arrow key selects a button.
//! Escape picks the cancel button. Its look is to be settled with the rest of the UI
//! (plan, "UI 整備").

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

actions!(prompt, [SelectNextAnswer, SelectPreviousAnswer]);

/// The prompt's key context. Tab is bound here, deeper than GPUI Kit's own Tab (which
/// moves keyboard focus), so it moves the selection like the arrow keys, and focus never
/// leaves the prompt for the window behind it.
const CONTEXT: &str = "NePrompt";

pub fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("tab", SelectNextAnswer, Some(CONTEXT)),
        KeyBinding::new("shift-tab", SelectPreviousAnswer, Some(CONTEXT)),
    ]);
    cx.set_prompt_builder(build);
}

fn build(
    _level: PromptLevel,
    message: &str,
    detail: Option<&str>,
    actions: &[PromptButton],
    handle: PromptHandle,
    window: &mut Window,
    cx: &mut App,
) -> RenderablePromptHandle {
    let view = cx.new(|cx| Prompt {
        message: message.into(),
        detail: detail.map(Into::into),
        actions: actions.to_vec(),
        selected: default_index(actions),
        focus: cx.focus_handle(),
    });
    handle.with_view(view, window, cx)
}

struct Prompt {
    message: SharedString,
    detail: Option<SharedString>,
    actions: Vec<PromptButton>,
    /// The button Enter presses.
    selected: Option<usize>,
    focus: FocusHandle,
}

/// The `Ok` button, if there is one.
fn default_index(actions: &[PromptButton]) -> Option<usize> {
    actions
        .iter()
        .position(|action| matches!(action, PromptButton::Ok(_)))
}

/// The button selected after stepping forward or back from `selected`, round the ends.
/// From no selection, forward selects the first button and back the last.
fn step(selected: Option<usize>, len: usize, forward: bool) -> Option<usize> {
    if len == 0 {
        return None;
    }
    Some(match (selected, forward) {
        (None, true) => 0,
        (None, false) => len - 1,
        (Some(index), true) => (index + 1) % len,
        (Some(index), false) => (index + len - 1) % len,
    })
}

impl Prompt {
    /// Escape picks the cancel button, or the last one.
    fn cancel_index(&self) -> usize {
        self.actions
            .iter()
            .position(|action| matches!(action, PromptButton::Cancel(_)))
            .unwrap_or(self.actions.len().saturating_sub(1))
    }

    fn select_next(&mut self, _: &SelectNextAnswer, _: &mut Window, cx: &mut Context<Self>) {
        self.move_selection(true, cx);
    }

    fn select_previous(
        &mut self,
        _: &SelectPreviousAnswer,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.move_selection(false, cx);
    }

    fn move_selection(&mut self, forward: bool, cx: &mut Context<Self>) {
        self.selected = step(self.selected, self.actions.len(), forward);
        cx.notify();
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let forward = match event.keystroke.key.as_str() {
            "right" | "down" => true,
            "left" | "up" => false,
            "escape" => {
                cx.stop_propagation();
                cx.emit(PromptResponse(self.cancel_index()));
                return;
            }
            "enter" | "space" => {
                cx.stop_propagation();
                if let Some(index) = self.selected {
                    cx.emit(PromptResponse(index));
                }
                return;
            }
            _ => return,
        };
        cx.stop_propagation();
        self.move_selection(forward, cx);
    }
}

impl EventEmitter<PromptResponse> for Prompt {}

impl Focusable for Prompt {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Prompt {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let selected = self.selected;
        let buttons = self.actions.iter().enumerate().map(|(index, action)| {
            Button::new(("prompt-answer", index))
                .small()
                // The selection, not keyboard focus, says which button Enter presses.
                .tab_stop(false)
                .label(action.label().clone())
                .map(|button| {
                    if selected == Some(index) {
                        button.primary()
                    } else {
                        button.outline()
                    }
                })
                .on_click(cx.listener(move |_, _, _, cx| {
                    cx.stop_propagation();
                    cx.emit(PromptResponse(index));
                }))
        });
        let card = v_flex()
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::select_next))
            .on_action(cx.listener(Self::select_previous))
            .on_key_down(cx.listener(Self::on_key_down))
            .w(px(420.))
            .p_4()
            .gap_3()
            .rounded_lg()
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().popover)
            .text_color(cx.theme().popover_foreground)
            .shadow_lg()
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(self.message.clone()),
            )
            .when_some(self.detail.clone(), |this, detail| {
                this.child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(detail),
                )
            })
            .child(h_flex().justify_end().gap_2().children(buttons));
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(cx.theme().overlay)
            .occlude()
            .child(card)
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: GPUI's own `test` attribute would come with it.
    use super::{default_index, step};
    use gpui_kit::PromptButton;

    #[test]
    fn the_ok_button_is_the_default() {
        let answers = [
            PromptButton::ok("保存"),
            PromptButton::new("保存しない"),
            PromptButton::cancel("キャンセル"),
        ];
        assert_eq!(default_index(&answers), Some(0));
    }

    #[test]
    fn without_an_ok_button_nothing_is_the_default() {
        let answers = [
            PromptButton::new("上書き"),
            PromptButton::new("変更を破棄"),
            PromptButton::cancel("キャンセル"),
        ];
        assert_eq!(default_index(&answers), None);
    }

    #[test]
    fn steps_round_the_ends() {
        assert_eq!(step(Some(0), 3, true), Some(1));
        assert_eq!(step(Some(2), 3, true), Some(0));
        assert_eq!(step(Some(0), 3, false), Some(2));
        assert_eq!(step(None, 3, true), Some(0));
        assert_eq!(step(None, 3, false), Some(2));
        assert_eq!(step(None, 0, true), None);
    }
}
