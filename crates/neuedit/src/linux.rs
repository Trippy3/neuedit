//! Workarounds for Linux-only bugs fixed upstream but not yet released.
//! Remove each once the release that carries its fix is in use.

/// GNOME loads libcanberra-gtk-module into every GTK process. When a WebView's GTK window
/// is destroyed, the module reads X11 properties of that window to play a sound after the
/// window is gone, and GDK aborts on the BadWindow error. Turn GTK's event sounds off for
/// this process. Fixed in gpui-webview by longbridge/gpui-kit#4855 (merged, unreleased).
#[cfg(target_os = "linux")]
pub fn silence_gtk() {
    use gtk::prelude::GtkSettingsExt as _;
    if let Some(settings) = gtk::Settings::default() {
        settings.set_gtk_enable_event_sounds(false);
        settings.set_gtk_enable_input_feedback_sounds(false);
    }
}

#[cfg(not(target_os = "linux"))]
pub fn silence_gtk() {}

/// The X11 window of `window`.
#[cfg(target_os = "linux")]
pub fn window_id(window: &gpui_kit::Window) -> Option<u32> {
    use wry::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Xcb(handle) => Some(handle.window.get()),
        _ => None,
    }
}

#[cfg(not(target_os = "linux"))]
pub fn window_id(_: &gpui_kit::Window) -> Option<u32> {
    None
}

/// Give the keyboard back to the window `host` if `webview`'s page has it, as
/// gpui-webview does when it hides a page. It does not when it only moves one.
#[cfg(target_os = "linux")]
pub fn give_back_keyboard(webview: &wry::WebView, host: u32) {
    use gdkx11::{X11Display, X11Window};
    use gtk::glib::translate::ToGlibPtr as _;
    use gtk::prelude::*;
    use wry::WebViewExtUnix as _;
    use x11::xlib;

    let page = webview.webview().window().map(|window| window.toplevel());
    let Some(page) = page.and_then(|window| window.downcast::<X11Window>().ok()) else {
        return;
    };
    let display = gtk::gdk::Display::default();
    let Some(display) = display.and_then(|display| display.downcast::<X11Display>().ok()) else {
        return;
    };
    // SAFETY: `display` is a live GdkX11Display; its Xlib connection lives as long as it.
    let xdisplay = unsafe { gdkx11::ffi::gdk_x11_display_get_xdisplay(display.to_glib_none().0) };
    let (mut focused, mut revert_to) = (0, 0);
    display.error_trap_push();
    // SAFETY: A valid Xlib connection and out pointers; errors (the window is gone) are
    // caught by the trap.
    unsafe {
        xlib::XGetInputFocus(xdisplay, &mut focused, &mut revert_to);
        if focused == page.xid() {
            let host = host.into();
            xlib::XSetInputFocus(xdisplay, host, xlib::RevertToParent, xlib::CurrentTime);
        }
    }
    display.error_trap_pop_ignored();
}

#[cfg(not(target_os = "linux"))]
pub fn give_back_keyboard(_: &wry::WebView, _: u32) {}
