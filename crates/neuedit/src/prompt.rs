//! Neu Edit's in-window prompts ("save changes?"). X11 has no native dialog, and GPUI's
//! fallback answers only to clicks; this one follows the theme and the keyboard.
//!
//! Enter alone never loses anything. It presses the selected button, which is `Ok` when
//! the prompt opens, or the cancel button if there is no `Ok` (where every other answer
//! loses something). Those other answers are drawn in red. The answers are shown from the
//! last to the first, as GNOME places them: cancel at the left, `Ok` at the right. So Tab
//! goes from `Ok` round to cancel, and Tab and Enter lose nothing either. Escape picks the
//! cancel button.

use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::update::guide;
use crate::{assets, theme};

actions!(prompt, [SelectNextAnswer, SelectPreviousAnswer]);

/// The prompt's key context. Tab is bound here, deeper than GPUI Kit's own Tab (which
/// moves keyboard focus), so it moves the selection like the arrow keys, and focus never
/// leaves the prompt for the window behind it.
const CONTEXT: &str = "NePrompt";
/// The size of the app's icon beside what is told about the app.
const ICON: Pixels = px(64.);

pub fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("tab", SelectNextAnswer, Some(CONTEXT)),
        KeyBinding::new("shift-tab", SelectPreviousAnswer, Some(CONTEXT)),
    ]);
    cx.set_prompt_builder(build);
}

fn build(
    level: PromptLevel,
    message: &str,
    detail: Option<&str>,
    actions: &[PromptButton],
    handle: PromptHandle,
    window: &mut Window,
    cx: &mut App,
) -> RenderablePromptHandle {
    if let Some(guide) = guide::take(cx) {
        return handle.with_view(guide, window, cx);
    }
    let view = cx.new(|cx| Prompt {
        message: message.into(),
        detail: detail.map(Into::into),
        selected: default_index(actions),
        actions: actions.to_vec(),
        focus: cx.focus_handle(),
        about_app: matches!(level, PromptLevel::Info),
    });
    handle.with_view(view, window, cx)
}

struct Prompt {
    message: SharedString,
    detail: Option<SharedString>,
    actions: Vec<PromptButton>,
    /// The button Enter presses.
    selected: usize,
    focus: FocusHandle,
    /// It asks nothing and tells about Neu Edit itself, so the app's icon is shown.
    about_app: bool,
}

/// The `Ok` button, or the cancel button if there is none.
fn default_index(actions: &[PromptButton]) -> usize {
    actions
        .iter()
        .position(|action| matches!(action, PromptButton::Ok(_)))
        .unwrap_or_else(|| cancel_index(actions))
}

/// The cancel button, or the last one.
fn cancel_index(actions: &[PromptButton]) -> usize {
    actions
        .iter()
        .position(|action| matches!(action, PromptButton::Cancel(_)))
        .unwrap_or(actions.len().saturating_sub(1))
}

/// The answer to the right of `selected`, or to its left, round the ends. The answers are
/// shown from the last to the first.
fn step(selected: usize, len: usize, right: bool) -> usize {
    match len {
        0 => 0,
        _ if right => (selected + len - 1) % len,
        _ => (selected + 1) % len,
    }
}

/// Whether the answer loses something: all that are neither `Ok` nor cancel do.
fn loses(action: &PromptButton) -> bool {
    matches!(action, PromptButton::Other(_))
}

impl Prompt {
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

    fn move_selection(&mut self, right: bool, cx: &mut Context<Self>) {
        self.selected = step(self.selected, self.actions.len(), right);
        cx.notify();
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let right = match event.keystroke.key.as_str() {
            "right" | "down" => true,
            "left" | "up" => false,
            "escape" => {
                cx.stop_propagation();
                cx.emit(PromptResponse(cancel_index(&self.actions)));
                return;
            }
            "enter" | "space" => {
                cx.stop_propagation();
                cx.emit(PromptResponse(self.selected));
                return;
            }
            _ => return,
        };
        cx.stop_propagation();
        self.move_selection(right, cx);
    }
}

impl Prompt {
    /// The button for one answer. The selection is drawn here, not by keyboard focus,
    /// which stays with the prompt.
    fn answer(&self, index: usize, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let action = &self.actions[index];
        let colors = cx.theme();
        let (fill, on_fill, text) = if loses(action) {
            let dark = colors.mode.is_dark();
            (
                rgb(theme::RED).into(),
                rgb(theme::ON_RED).into(),
                theme::red_text(dark),
            )
        } else {
            (
                colors.primary,
                colors.primary_foreground,
                colors.popover_foreground,
            )
        };
        let hover = fill.opacity(0.12);
        h_flex()
            .id(("prompt-answer", index))
            .role(Role::Button)
            .aria_label(action.label().clone())
            .h(px(32.))
            .px_4()
            .flex_none()
            .items_center()
            .rounded_md()
            .border_1()
            .text_sm()
            .cursor_default()
            .map(|this| {
                if self.selected == index {
                    this.bg(fill).border_color(fill).text_color(on_fill)
                } else {
                    this.border_color(colors.border)
                        .text_color(text)
                        .hover(move |this| this.bg(hover))
                }
            })
            .child(action.label().clone())
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.stop_propagation();
                cx.emit(PromptResponse(index));
            }))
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
        let answers: Vec<_> = (0..self.actions.len())
            .rev()
            .map(|index| self.answer(index, cx))
            .collect();
        let text = v_flex()
            .min_w_0()
            .gap_3()
            .child(
                div()
                    .text_base()
                    .font_weight(FontWeight::BOLD)
                    .child(self.message.clone()),
            )
            .when_some(self.detail.clone(), |this, detail| {
                this.child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(detail),
                )
            });
        let card = v_flex()
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::select_next))
            .on_action(cx.listener(Self::select_previous))
            .on_key_down(cx.listener(Self::on_key_down))
            .w(px(460.))
            .max_w_full()
            .p_5()
            .gap_3()
            .rounded_lg()
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().popover)
            .text_color(cx.theme().popover_foreground)
            .shadow_lg()
            .map(|this| {
                if self.about_app {
                    let icon = img(assets::ICON).size(ICON).flex_none();
                    this.child(h_flex().gap_4().items_center().child(icon).child(text))
                } else {
                    this.child(text)
                }
            })
            .child(h_flex().mt_2().justify_end().gap_2().children(answers));
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .p_4()
            .bg(cx.theme().overlay)
            .occlude()
            .child(card)
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: GPUI's own `test` attribute would come with it.
    use super::{cancel_index, default_index, loses, step};
    use gpui_kit::PromptButton;

    fn save() -> [PromptButton; 3] {
        [
            PromptButton::ok("保存"),
            PromptButton::new("保存しない"),
            PromptButton::cancel("キャンセル"),
        ]
    }

    fn overwrite() -> [PromptButton; 3] {
        [
            PromptButton::new("上書き"),
            PromptButton::new("編集を破棄"),
            PromptButton::cancel("キャンセル"),
        ]
    }

    #[test]
    fn enter_loses_nothing_when_a_prompt_opens() {
        assert_eq!(default_index(&save()), 0);
        assert_eq!(default_index(&overwrite()), 2);
        for answers in [save(), overwrite()] {
            assert!(!loses(&answers[default_index(&answers)]));
        }
    }

    #[test]
    fn tab_and_enter_lose_nothing_when_asked_to_save() {
        let answers = save();
        let next = step(default_index(&answers), answers.len(), true);
        assert_eq!(next, cancel_index(&answers));
    }

    #[test]
    fn only_answers_that_lose_something_are_red() {
        assert_eq!(save().map(|answer| loses(&answer)), [false, true, false]);
        assert_eq!(
            overwrite().map(|answer| loses(&answer)),
            [true, true, false]
        );
        assert!(!loses(&PromptButton::Ok("OK".into())));
    }

    #[test]
    fn steps_to_the_side_shown_round_the_ends() {
        // Shown as 2, 1, 0.
        assert_eq!(step(2, 3, true), 1);
        assert_eq!(step(0, 3, true), 2);
        assert_eq!(step(1, 3, false), 2);
        assert_eq!(step(2, 3, false), 0);
        assert_eq!(step(0, 1, true), 0);
        assert_eq!(step(0, 0, true), 0);
    }
}
