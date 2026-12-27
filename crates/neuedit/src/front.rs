//! Bringing Neu Edit to the front, when files come from outside or it has to ask something.
//!
//! On Linux the window manager does it all for a window that asks. On macOS a window only
//! comes before the app's other windows: the app has to come forward too, and a window in the
//! Dock has to come out of it.

use gpui_kit::*;

/// Bring `window` before all others, and give it the keyboard.
pub fn raise(window: &mut Window, cx: &mut App) {
    #[cfg(target_os = "macos")]
    take_out_of_dock(window, cx);
    window.activate_window();
    come_forward(cx);
}

/// Bring the app before other apps.
pub fn come_forward(cx: &App) {
    if cfg!(target_os = "macos") {
        cx.activate(true);
    }
}

/// The view that GPUI draws `window` in, and that takes its input.
#[cfg(target_os = "macos")]
pub fn native_view(window: &Window) -> Option<objc2::rc::Retained<objc2_app_kit::NSView>> {
    use wry::raw_window_handle::{HasWindowHandle, RawWindowHandle};

    let Ok(RawWindowHandle::AppKit(handle)) =
        HasWindowHandle::window_handle(window).map(|handle| handle.as_raw())
    else {
        return None;
    };
    // SAFETY: GPUI gives the window's live view, and this is the main thread.
    unsafe { objc2::rc::Retained::retain(handle.ns_view.as_ptr().cast()) }
}

#[cfg(target_os = "macos")]
fn take_out_of_dock(window: &Window, cx: &mut App) {
    let Some(native) = native_view(window).and_then(|view| view.window()) else {
        return;
    };
    if native.isMiniaturized() {
        // Not now: AppKit calls GPUI back at once, which is in the middle of something.
        cx.spawn(async move |_| native.deminiaturize(None)).detach();
    }
}
