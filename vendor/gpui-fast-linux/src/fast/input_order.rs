// Added for Neu Edit: see vendor/README.md.
//! For the app: acting in the order of the input.
//!
//! What the app does on its own (files another process hands over, a timer)
//! runs between events, and so overtakes a key that is still with the input
//! method (`fast::xim_order`). If it moves the focus, the key then edits the
//! other document. [`after_input`] gives such an action a place among the
//! input: it runs once the keys and presses before it are done with, and those
//! after it wait for it. That takes a moment, or about [`STUCK`] if the input
//! method does not answer (twice that if the context's creation is what it
//! left unanswered first); the keys are then handled without it.
//!
//! [`STUCK`]: crate::fast::xim_order::STUCK

use std::{
    cell::RefCell,
    rc::{Rc, Weak},
    time::Instant,
};

use crate::fast::xim_order::Held;
use crate::linux::{X11Client, X11ClientState};

thread_local! {
    static CLIENT: RefCell<Weak<RefCell<X11ClientState>>> = const { RefCell::new(Weak::new()) };
}

/// Notes the client whose input counts, as it is created.
pub(crate) fn register(client: &X11Client) {
    CLIENT.set(Rc::downgrade(&client.0));
}

fn client() -> Option<X11Client> {
    CLIENT.with_borrow(Weak::upgrade).map(X11Client)
}

/// Runs `action` on this thread, the main one, once the input before it is
/// done with: before this returns if there is none, or without X11 or an input
/// method. It is dropped if the client goes first. Do not call this while the
/// app is borrowed (from an `update`, or an event's handler): both the keys and
/// `action` may need it.
pub fn after_input(action: impl FnOnce() + 'static) {
    let Some(client) = client() else {
        return action();
    };
    {
        let mut state = client.0.borrow_mut();
        let Some(handler) = state.xim_handler.as_mut() else {
            drop(state);
            return action();
        };
        handler
            .fast_contexts
            .order
            .hold(Held::Call(Box::new(action)), Instant::now());
    }
    crate::fast::xim::advance(&client);
}

/// Ends the composition in the X11 window `window`, if there is one, as a press
/// there would: the field keeps the text it shows, and what the input method
/// still sends about it goes to that text. For an `after_input` action, before
/// it moves the focus within the window. Do not call this while the app is
/// borrowed either.
pub fn leave_composition(window: u32) {
    let Some(client) = client() else {
        return;
    };
    if let Some(target) = client.get_window(window) {
        crate::fast::xim::leave_composition(&client, window, &target);
    }
}
