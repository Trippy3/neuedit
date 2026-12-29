//! What a window without a file shows: how to get one.

use gpui_kit::component::v_flex;
use gpui_kit::*;
use ne_core::shortcut::{self, Shortcut};

use super::Workspace;
use crate::actions::OpenFiles;
use crate::assets::{ICON_FOLDER, ICON_NEW_FILE, LOGO_DARK, LOGO_LIGHT, LOGO_SIZE};
use crate::look::{KeyboardPlace, Look, icon};

const RADIUS: Pixels = px(7.);

/// The keyboard's place on each of the two buttons.
pub(super) struct Buttons {
    handles: [FocusHandle; 2],
    pub(super) keyboard: KeyboardPlace,
}

impl Buttons {
    pub(super) fn new(cx: &mut Context<Workspace>) -> Self {
        Self {
            handles: [(); 2].map(|()| cx.focus_handle().tab_index(0).tab_stop(true)),
            keyboard: KeyboardPlace::default(),
        }
    }
}

/// One of the two, as wide as both: an icon, what it does, and its key at the end.
fn button(
    id: &'static str,
    path: &'static str,
    name: &'static str,
    keys: Option<String>,
    color: Hsla,
) -> Stateful<Div> {
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(name)
        .relative()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(11.))
        .w_full()
        .h(px(44.))
        .px(px(17.))
        .rounded(RADIUS)
        .font_weight(FontWeight::MEDIUM)
        .text_color(color)
        .cursor_pointer()
        .child(icon(path, px(18.), color))
        .child(div().flex_1().min_w_0().child(name))
        .children(keys.map(|keys| {
            div()
                .flex_none()
                .text_size(px(13.))
                .font_weight(FontWeight::NORMAL)
                .opacity(0.86)
                .child(keys)
        }))
}

impl Workspace {
    pub(super) fn blank_view(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let mac = cfg!(target_os = "macos");
        let look = Look::of(cx);
        let logo = if look.dark { LOGO_DARK } else { LOGO_LIGHT };
        let (width, height) = LOGO_SIZE;
        let Buttons { handles, keyboard } = &self.blank_buttons;
        let [open_handle, new_handle] = handles;
        let open = button(
            "blank-open",
            ICON_FOLDER,
            "ファイルを開く",
            shortcut::label(Shortcut::OpenFiles, mac),
            look.on_primary,
        )
        .track_focus(open_handle)
        .bg(look.primary)
        .hover(|style| style.bg(look.primary_hover))
        .on_click(cx.listener(|this, _, window, cx| this.choose_files(&OpenFiles, window, cx)))
        .children(look.ring(open_handle, keyboard, RADIUS, px(0.), window));
        // TODO: comes with new files, and so does its key. Not to be released before that.
        let keys = if mac { "⌘N" } else { "Ctrl+N" };
        let new = button(
            "blank-new",
            ICON_NEW_FILE,
            "新規ファイル",
            Some(keys.into()),
            look.text,
        )
        .track_focus(new_handle)
        .border_1()
        .border_color(look.line)
        .hover(|style| style.bg(look.panel))
        .children(look.ring(new_handle, keyboard, RADIUS, px(1.), window));
        // A little above the middle, where it looks to be in it.
        let above_middle = window.viewport_size().height * 0.05;
        v_flex()
            .id("blank")
            .track_focus(&self.focus_handle)
            .size_full()
            .items_center()
            .justify_center()
            .overflow_y_scroll()
            .px(px(16.))
            .py(px(22.))
            .bg(look.ground)
            .text_size(px(14.))
            .line_height(relative(1.5))
            .child(
                v_flex()
                    .flex_none()
                    .w_full()
                    .max_w(px(280.))
                    .mb(above_middle)
                    .items_center()
                    .gap(px(10.))
                    .child(img(logo).w(px(width)).h(px(height)).flex_none().mb(px(24.)))
                    .child(open)
                    .child(new),
            )
    }
}
