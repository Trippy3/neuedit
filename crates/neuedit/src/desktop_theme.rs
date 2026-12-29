//! Whether the desktop is dark, known before the first window is drawn. GPUI asks the desktop
//! too, but has its answer after that: on a dark desktop, a light window would show for a
//! moment. Linux only; macOS tells GPUI at once.

use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use gtk::gio::{self, prelude::*};
use gtk::glib::{Variant, VariantTy};

/// The start does not wait longer than this. The answer usually takes a few milliseconds, and
/// GPUI gets ready meanwhile.
const LONGEST: Duration = Duration::from_millis(100);

/// The question, on its way to the desktop.
pub struct Asked(Receiver<bool>);

/// Ask beside what else is to be done at the start.
pub fn ask() -> Asked {
    let (sender, receiver) = channel();
    std::thread::spawn(move || {
        // Without an answer, as where there is no such service, it is GPUI's to tell.
        if let Some(dark) = desktop_is_dark() {
            let _ = sender.send(dark);
        }
    });
    Asked(receiver)
}

impl Asked {
    /// `None`: the desktop does not say, or not in time.
    pub fn dark(self) -> Option<bool> {
        self.0.recv_timeout(LONGEST).ok()
    }
}

fn desktop_is_dark() -> Option<bool> {
    let bus = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE).ok()?;
    // This connection is shared in the process, and would end it when the bus goes away.
    bus.set_exit_on_close(false);
    let reply = bus.call_sync(
        Some("org.freedesktop.portal.Desktop"),
        "/org/freedesktop/portal/desktop",
        "org.freedesktop.portal.Settings",
        "Read",
        Some(&("org.freedesktop.appearance", "color-scheme").to_variant()),
        VariantTy::new("(v)").ok(),
        gio::DBusCallFlags::NONE,
        i32::try_from(LONGEST.as_millis()).unwrap_or(i32::MAX),
        gio::Cancellable::NONE,
    );
    says_dark(&reply.ok()?)
}

/// `Read` answers with a value in a value; 1 stands for dark, 0 for no preference, 2 for light.
fn says_dark(reply: &Variant) -> Option<bool> {
    let mut value = reply.try_child_value(0)?;
    while let Some(inner) = value.as_variant() {
        value = inner;
    }
    value.get::<u32>().map(|scheme| scheme == 1)
}

#[cfg(test)]
mod tests {
    use gtk::glib::prelude::*;

    use super::says_dark;

    #[test]
    fn the_answer_of_the_desktop_is_understood() {
        let nested = |scheme: u32| (scheme.to_variant().to_variant(),).to_variant();
        assert_eq!(says_dark(&nested(1)), Some(true));
        assert_eq!(says_dark(&nested(0)), Some(false));
        assert_eq!(says_dark(&nested(2)), Some(false));
        assert_eq!(says_dark(&("dark".to_variant(),).to_variant()), None);
    }
}
