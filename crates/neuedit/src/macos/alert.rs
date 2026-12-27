//! Telling the user why Neu Edit does not start. Started from Finder, there is no terminal to
//! read it in, and no window yet.

use objc2::MainThreadMarker;
use objc2_app_kit::NSAlert;
use objc2_foundation::NSString;

/// Show `message` until the user has read it.
pub fn alert(message: &str) {
    if let Some(main) = MainThreadMarker::new() {
        let alert = NSAlert::new(main);
        alert.setMessageText(&NSString::from_str(message));
        alert.runModal();
    }
}
