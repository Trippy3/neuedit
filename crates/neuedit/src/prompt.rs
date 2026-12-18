//! Neu Edit's in-window prompts ("save changes?"). X11 has no native dialog, and GPUI's
//! fallback answers only to clicks; this one follows the theme, takes Escape for the
//! cancel button and Enter for the default one. Its look is to be settled with the rest
//! of the UI (plan, "UI 整備").

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

pub fn init(cx: &mut App) {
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
        focus: cx.focus_handle(),
    });
    handle.with_view(view, window, cx)
}

struct Prompt {
    message: SharedString,
    detail: Option<SharedString>,
    actions: Vec<PromptButton>,
    focus: FocusHandle,
}

impl Prompt {
    /// Escape picks the cancel button, or the last one.
    fn cancel_index(&self) -> usize {
        self.actions
            .iter()
            .position(|action| matches!(action, PromptButton::Cancel(_)))
            .unwrap_or(self.actions.len().saturating_sub(1))
    }

    /// Enter picks the OK button, or the first one.
    fn default_index(&self) -> usize {
        self.actions
            .iter()
            .position(|action| matches!(action, PromptButton::Ok(_)))
            .unwrap_or(0)
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let answer = match event.keystroke.key.as_str() {
            "escape" => self.cancel_index(),
            "enter" => self.default_index(),
            _ => return,
        };
        cx.stop_propagation();
        cx.emit(PromptResponse(answer));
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
        let default = self.default_index();
        let buttons = self.actions.iter().enumerate().map(|(index, action)| {
            Button::new(("prompt-answer", index))
                .small()
                .label(action.label().clone())
                .map(|button| {
                    if index == default {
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
            .track_focus(&self.focus)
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
            .child(div().text_sm().child(self.message.clone()))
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
