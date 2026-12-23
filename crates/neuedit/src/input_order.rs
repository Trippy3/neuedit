//! Acting in the order of the user's input.
//!
//! On X11 a key goes to the input method first and comes back a little later (or much
//! later, if the input method is slow). What Neu Edit does on its own between events,
//! such as opening a file another `neuedit` hands over, would overtake it: with the other tab
//! selected first, a Delete typed in one document edits the other. Clicks and keys keep
//! their order in the patched gpui-fast-linux (`vendor/README.md`); what moves the
//! keyboard focus without an event of its own goes through [`after_input`].
//!
//! Official GPUI has no such order, and neither have other systems: there the action
//! runs at once.

use futures::channel::oneshot;
use gpui_kit::*;

/// Run `action` once the input that came before is done with; input that comes later
/// waits for it. Without an answer from the input method that takes about a second at
/// most. Not to be polled in an `update`. An error means the app is quitting.
pub async fn after_input<R: 'static>(action: impl FnOnce() -> R + 'static) -> anyhow::Result<R> {
    let (done, result) = oneshot::channel();
    run_after_input(move || {
        let _ = done.send(action());
    });
    Ok(result.await?)
}

#[cfg(all(target_os = "linux", feature = "gpui-fast"))]
fn run_after_input(action: impl FnOnce() + 'static) {
    gpui_platform_linux::after_input(action);
}

#[cfg(not(all(target_os = "linux", feature = "gpui-fast")))]
fn run_after_input(action: impl FnOnce() + 'static) {
    action();
}

/// Before another tab of the window is selected, end the composition in it: the text it
/// shows stays in the document, as when the user clicks a tab, and what the input method
/// still commits goes there too. For an [`after_input`] action, not in an `update`.
#[cfg(all(target_os = "linux", feature = "gpui-fast"))]
pub fn leave_composition(window: AnyWindowHandle, cx: &mut AsyncApp) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let id = window.update(cx, |_, window, _| {
        match HasWindowHandle::window_handle(window).map(|handle| handle.as_raw()) {
            Ok(RawWindowHandle::Xcb(handle)) => Some(handle.window.get()),
            _ => None,
        }
    });
    if let Ok(Some(id)) = id {
        gpui_platform_linux::leave_composition(id);
    }
}

#[cfg(not(all(target_os = "linux", feature = "gpui-fast")))]
pub fn leave_composition(_: AnyWindowHandle, _: &mut AsyncApp) {}
