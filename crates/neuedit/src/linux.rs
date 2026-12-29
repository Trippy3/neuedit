//! What only Linux needs. Most are workarounds for bugs fixed upstream but not yet released:
//! remove each once the release that carries its fix is in use.

/// Have memory of 1 MB and more given back to the system as soon as it is freed. Left to
/// itself, glibc raises this limit to 32 MB as such pieces come and go, and keeps the parts of
/// closed pictures: over 400 MB after eight large ones. No bug, so this one stays.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
pub fn give_back_memory() {
    const LEAST: libc::c_int = 1024 * 1024;
    // SAFETY: it takes two numbers, and may be called at any time.
    if unsafe { libc::mallopt(libc::M_MMAP_THRESHOLD, LEAST) } == 0 {
        eprintln!("the memory of closed pictures may be kept: mallopt failed");
    }
}

#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
pub fn give_back_memory() {}

/// A document was closed: soon have the memory it leaves given back to the system.
///
/// glibc keeps small pieces in areas, one for nearly every thread, and seldom gives any of
/// them back: a long Markdown file, opened and closed 16 times, left 470 MB. Fewer areas would
/// keep less, too, but have the threads wait for each other: opening six such files at once
/// took twice as long. No bug, so this one stays.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
pub fn give_back_after_closing(cx: &gpui_kit::App) {
    use gpui_kit::AppContext as _;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    /// Until what the document used is free, and others closed with it are gone, too.
    const LATER: Duration = Duration::from_secs(1);
    static WAITING: AtomicBool = AtomicBool::new(false);
    if WAITING.swap(true, Ordering::Relaxed) {
        return;
    }
    let executor = cx.background_executor().clone();
    cx.background_spawn(async move {
        executor.timer(LATER).await;
        WAITING.store(false, Ordering::Relaxed);
        // SAFETY: it takes a number, and may be called at any time, on any thread.
        unsafe { libc::malloc_trim(0) };
    })
    .detach();
}

#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
pub fn give_back_after_closing(_: &gpui_kit::App) {}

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
