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
