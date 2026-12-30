//! What tells how to get the newer version. It is shown as a prompt, over everything else.

use gpui_kit::component::input::Copy;
use gpui_kit::component::text::{TextView, TextViewState, TextViewStyle};
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::*;
use ne_core::update::{Version, Way};

use super::OWN;
use crate::look::{KeyboardPlace, Look};

actions!(update_guide, [GoOn]);

const CONTEXT: &str = "NeUpdate";
const WIDTH: Pixels = px(440.);
const CORNER: Pixels = px(5.);
const COPY: &str = if cfg!(target_os = "macos") {
    "cmd-c"
} else {
    "ctrl-c"
};
const LATER: &str = "まだ届いていない場合は、少し後でもう一度試してください";

pub(super) fn init(cx: &mut App) {
    cx.set_global(Next(None));
    cx.bind_keys([
        KeyBinding::new("tab", GoOn, Some(CONTEXT)),
        KeyBinding::new("shift-tab", GoOn, Some(CONTEXT)),
        KeyBinding::new(COPY, Copy, Some(CONTEXT)),
    ]);
}

/// What the next prompt shows in place of a question.
struct Next(Option<Entity<Guide>>);

impl Global for Next {}

/// The next prompt is to be the guide to `newer`.
pub fn prepare(newer: Version, cx: &mut App) {
    let guide = cx.new(|cx| Guide::new(newer, cx));
    cx.global_mut::<Next>().0 = Some(guide);
}

/// The guide, if the prompt that opens is one.
pub fn take(cx: &mut App) -> Option<Entity<Guide>> {
    cx.global_mut::<Next>().0.take()
}

pub struct Guide {
    newer: Version,
    told: &'static str,
    command: Option<(&'static str, Entity<TextViewState>)>,
    /// Has the keyboard after a click beside everything.
    focus: FocusHandle,
    changes: FocusHandle,
    close: FocusHandle,
    keyboard: KeyboardPlace,
}

impl Guide {
    fn new(newer: Version, cx: &mut Context<Self>) -> Self {
        let (told, command) = Way::here().told();
        let command =
            command.map(|command| (command, cx.new(|cx| TextViewState::markdown(command, cx))));
        Self {
            newer,
            told,
            command,
            focus: cx.focus_handle(),
            changes: cx.focus_handle(),
            close: cx.focus_handle(),
            keyboard: KeyboardPlace::default(),
        }
    }

    /// There are two places for the keyboard, so it goes round either way.
    fn go_on(&mut self, _: &GoOn, window: &mut Window, cx: &mut Context<Self>) {
        let next = match self.changes.is_focused(window) {
            true => &self.close,
            false => &self.changes,
        };
        next.focus(window, cx);
        cx.notify();
    }

    /// Nothing of the command is selected: all of it is meant.
    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if let Some((command, _)) = &self.command {
            cx.write_to_clipboard(ClipboardItem::new_string((*command).into()));
        }
    }

    fn command(&self, look: &Look, cx: &App) -> Option<Div> {
        let (_, state) = self.command.as_ref()?;
        let text = TextView::new(state)
            .style(TextViewStyle::default().paragraph_gap(rems(0.)))
            .selectable(true)
            .text_color(look.text);
        let panel = div()
            .p(px(12.))
            .rounded(CORNER)
            .bg(look.panel)
            .font_family(cx.theme().mono_font_family.clone())
            .child(text);
        let later = div()
            .mt(px(6.))
            .text_size(px(13.))
            .text_color(look.note)
            .child(LATER);
        Some(div().mt(px(15.)).child(panel).child(later))
    }

    fn changes(&self, look: &Look, window: &Window) -> Stateful<Div> {
        let page = self.newer.page();
        div()
            .id("update-changes")
            .track_focus(&self.changes)
            .role(Role::Link)
            .aria_label("変更点を見る")
            .relative()
            .cursor_pointer()
            .text_color(look.accent)
            .underline()
            .on_click(move |_, _, cx| cx.open_url(&page))
            .child("変更点を見る ↗")
            .children(look.ring(&self.changes, &self.keyboard, px(3.), px(0.), window))
    }

    fn close(&self, look: &Look, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let panel = look.panel;
        h_flex()
            .id("update-close")
            .track_focus(&self.close)
            .role(Role::Button)
            .aria_label("閉じる")
            .relative()
            .cursor_pointer()
            .justify_center()
            .min_h(px(32.))
            .px(px(12.))
            .rounded(CORNER)
            .border_1()
            .border_color(look.line)
            .hover(move |style| style.bg(panel))
            .on_click(cx.listener(|_, _, _, cx| cx.emit(PromptResponse(0))))
            .child("閉じる")
            .children(look.ring(&self.close, &self.keyboard, CORNER, px(1.), window))
    }
}

impl EventEmitter<PromptResponse> for Guide {}

impl Focusable for Guide {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.changes.clone()
    }
}

impl Render for Guide {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.keyboard.look(window, cx);
        let look = Look::of(cx);
        let title = format!("Neu Edit {} が利用できます", self.newer);
        let shade = rgb(0x001820);
        let shadow = BoxShadow::new(px(0.), px(12.), Hsla::from(shade).opacity(0.267))
            // What CSS calls a blur of 48 pixels.
            .blur_radius(px(24.));
        let card = v_flex()
            .id("update-guide")
            .role(Role::Dialog)
            .aria_label(title.clone())
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::go_on))
            .on_action(cx.listener(Self::copy))
            .on_key_down(cx.listener(|_, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    cx.stop_propagation();
                    cx.emit(PromptResponse(0));
                }
            }))
            .w(WIDTH)
            .max_w(relative(0.94))
            .p(px(24.))
            .rounded(px(10.))
            .border_1()
            .border_color(look.line)
            .bg(look.ground)
            .shadow(vec![shadow])
            .text_color(look.text)
            // A prompt is outside of what has the font of the app.
            .font_family(cx.theme().font_family.clone())
            .text_size(px(14.))
            .line_height(relative(1.5))
            .child(
                div()
                    .text_size(px(18.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(look.heading)
                    .child(title),
            )
            .child(div().mt(px(12.)).child(format!("現在のバージョン　{OWN}")))
            .child(div().mt(px(15.)).child(self.told))
            .children(self.command(&look, cx))
            .child(h_flex().mt(px(15.)).child(self.changes(&look, window)))
            .child(
                h_flex()
                    .mt(px(16.))
                    .justify_end()
                    .child(self.close(&look, window, cx)),
            );
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(Hsla::from(shade).opacity(0.333))
            .occlude()
            .child(card)
    }
}
