//! What the menu bar of macOS says about the window in use.

use gpui_kit::*;
use ne_core::kind::Mode;

use super::Workspace;
use crate::macos;

/// Keep it right: when something changes in the window in use, and when another one becomes
/// that. Without any window, `macos::init_menus` does it.
pub(super) fn watch(window: &mut Window, cx: &mut Context<Workspace>) {
    let own = window.window_handle();
    cx.observe_self(move |this, cx| {
        if cx.active_window() == Some(own) {
            this.tell_menus(cx);
        }
    })
    .detach();
    cx.observe_window_activation(window, |this, window, cx| {
        if window.is_window_active() {
            this.tell_menus(cx);
        }
    })
    .detach();
}

impl Workspace {
    fn tell_menus(&self, cx: &App) {
        macos::tell_menus(macos::Shown {
            source: self.switches_mode(cx)
                && self
                    .tabs
                    .active_item()
                    .is_some_and(|tab| tab.document.read(cx).mode() == Mode::Source),
            sidebar: self.folders_shown(),
        });
    }

    /// Whether the selected file can be shown rendered and as its source.
    pub(super) fn switches_mode(&self, cx: &App) -> bool {
        self.tabs
            .active_item()
            .is_some_and(|tab| tab.document.read(cx).switches_mode())
    }
}
