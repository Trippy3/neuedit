//! What the menus say about the window in use: the menu bar of macOS, and the window's own
//! menu elsewhere.

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::*;
use ne_core::kind::Mode;
use ne_core::menu::State;

use super::Workspace;
use crate::update;

/// Keep the menu bar right: when something changes in the window in use, and when another one
/// becomes that. Without any window, `macos::init_menus` does it.
#[cfg(target_os = "macos")]
pub(super) fn watch(window: &mut Window, cx: &mut Context<Workspace>) {
    let own = window.window_handle();
    cx.observe_self(move |this, cx| {
        if cx.active_window() == Some(own) {
            crate::macos::tell_menus(this.menu_state(cx));
        }
    })
    .detach();
    cx.observe_window_activation(window, |this, window, cx| {
        if window.is_window_active() {
            crate::macos::tell_menus(this.menu_state(cx));
        }
    })
    .detach();
}

impl Workspace {
    pub(super) fn menu_state(&self, cx: &App) -> State {
        State {
            source: self.switches_mode(cx)
                && self
                    .active_document()
                    .is_some_and(|document| document.read(cx).mode() == Mode::Source),
            sidebar: self.folders_shown(),
            dark: cx.theme().mode.is_dark(),
            newer: update::newer(cx),
        }
    }

    /// Whether the selected file can be shown rendered and as its source.
    pub(super) fn switches_mode(&self, cx: &App) -> bool {
        self.active_document()
            .is_some_and(|document| document.read(cx).switches_mode())
    }
}
