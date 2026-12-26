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

#[cfg(target_os = "macos")]
fn take_out_of_dock(window: &Window, cx: &mut App) {
    use objc2::rc::Retained;
    use objc2_app_kit::NSView;
    use wry::raw_window_handle::{HasWindowHandle, RawWindowHandle};

    let Ok(RawWindowHandle::AppKit(handle)) =
        HasWindowHandle::window_handle(window).map(|handle| handle.as_raw())
    else {
        return;
    };
    // SAFETY: GPUI gives the window's live view, and this is the main thread.
    let view: Option<Retained<NSView>> =
        unsafe { Retained::retain(handle.ns_view.as_ptr().cast()) };
    let Some(native) = view.and_then(|view| view.window()) else {
        return;
    };
    if native.isMiniaturized() {
        // Not now: AppKit calls GPUI back at once, which is in the middle of something.
        cx.spawn(async move |_| native.deminiaturize(None)).detach();
    }
}
