// Added for Neu Edit: see vendor/README.md.
//! The order of keys and pointer presses while an input method has the keys.
//!
//! A key goes to the input method and, if that does not want it, comes back a
//! little later; it may also wait here for its window's input context. A press
//! handled meanwhile overtakes it: a click on another tab after Delete moves
//! the focus first, and Delete then edits the other document. Nothing about
//! the key tells that later, and dropping it would lose input. So a press
//! waits until the keys before it are done with, and what follows the press
//! waits behind it. So does what else may move the focus: a request to close a
//! window, and what the app does on its own (`fast::input_order`). So does the
//! focus moving to another window: `FocusOut` ends the composition, and would
//! lose the keys the input method has yet to add to it.
//!
//! A forwarded key is done with when it, or a later one, comes back. A press
//! the input method took does not come back: IBus returns its release first and
//! then sends what the press did, so such a key is given [`TRAILING`] to show
//! something. An input method that answers nothing for [`STUCK`] is not waited
//! for (`InputContexts::step`).

use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

use x11rb::protocol::{Event, xproto};

/// How long a key waits for its input context, or a press for the answer to a
/// key, before the client goes on without the input method.
pub(crate) const STUCK: Duration = Duration::from_millis(500);

/// How long a press waits for what a key the input method took did.
pub(crate) const TRAILING: Duration = Duration::from_millis(50);

pub(crate) enum Held {
    Key(xproto::KeyPressEvent),
    /// A button press, a change of the focus or a request to close a window, or
    /// a pointer event after something held that is no key.
    Event(Event),
    /// What the app does in the order of the input (`fast::input_order`).
    Call(Box<dyn FnOnce()>),
}

impl Held {
    /// Does it: handles the event with `handle`, a key's without the input
    /// method, or makes the call.
    pub(crate) fn run(self, handle: impl FnOnce(Event)) {
        match self {
            // X11 sends presses and releases in the same struct, told apart by
            // the response type.
            Held::Key(key) if is_press(&key) => handle(Event::KeyPress(key)),
            Held::Key(key) => handle(Event::KeyRelease(key)),
            Held::Event(event) => handle(event),
            Held::Call(call) => call(),
        }
    }
}

struct Waiting {
    held: Held,
    since: Instant,
}

struct Sent {
    ic: u16,
    key: xproto::KeyPressEvent,
    since: Instant,
    /// When a later key came back without this press: the input method took it.
    taken: Option<Instant>,
}

impl Sent {
    fn settles_at(&self) -> Instant {
        self.taken
            .map_or(self.since + STUCK, |taken| taken + TRAILING)
    }
}

#[derive(Default)]
pub(crate) struct InputOrder {
    /// What has not been handled or forwarded yet, in order.
    waiting: VecDeque<Waiting>,
    /// Forwarded keys not known to be done with, in order.
    sent: VecDeque<Sent>,
    /// When the earliest running timer fires.
    timer: Option<Instant>,
}

impl InputOrder {
    pub(crate) fn hold(&mut self, held: Held, now: Instant) {
        self.waiting.push_back(Waiting { held, since: now });
    }

    /// Whether more than keys is held, so that pointer events have to wait too.
    pub(crate) fn holds_more_than_keys(&self) -> bool {
        self.waiting
            .iter()
            .any(|waiting| !matches!(waiting.held, Held::Key(_)))
    }

    /// The first thing held, and since when.
    pub(crate) fn first(&self) -> Option<(&Held, Instant)> {
        self.waiting
            .front()
            .map(|waiting| (&waiting.held, waiting.since))
    }

    pub(crate) fn take_first(&mut self) -> Option<Held> {
        self.waiting.pop_front().map(|waiting| waiting.held)
    }

    /// The keys held before anything else.
    fn keys(&self) -> impl Iterator<Item = &xproto::KeyPressEvent> {
        self.waiting
            .iter()
            .map_while(|waiting| match &waiting.held {
                Held::Key(key) => Some(key),
                Held::Event(_) | Held::Call(_) => None,
            })
    }

    /// The windows of those keys, in order.
    pub(crate) fn key_windows(&self) -> Vec<xproto::Window> {
        let mut windows = Vec::new();
        for key in self.keys() {
            if !windows.contains(&key.event) {
                windows.push(key.event);
            }
        }
        windows
    }

    /// Takes the first of those keys that is `window`'s.
    pub(crate) fn take_key(&mut self, window: xproto::Window) -> Option<xproto::KeyPressEvent> {
        let at = self.keys().position(|key| key.event == window)?;
        match self.waiting.remove(at)?.held {
            Held::Key(key) => Some(key),
            Held::Event(_) | Held::Call(_) => None,
        }
    }

    /// Takes all of those keys.
    pub(crate) fn take_keys(&mut self) -> Vec<xproto::KeyPressEvent> {
        let count = self.keys().count();
        self.waiting
            .drain(..count)
            .filter_map(|waiting| match waiting.held {
                Held::Key(key) => Some(key),
                Held::Event(_) | Held::Call(_) => None,
            })
            .collect()
    }

    /// Everything held, in order, when the connection is gone.
    pub(crate) fn into_held(self) -> impl Iterator<Item = Held> {
        self.waiting.into_iter().map(|waiting| waiting.held)
    }

    /// Notes that `key` was forwarded to `ic`.
    pub(crate) fn sent(&mut self, ic: u16, key: xproto::KeyPressEvent, now: Instant) {
        // Without a press waiting nobody looks at keys that are done with.
        self.sent
            .retain(|sent| sent.taken.is_none() || sent.settles_at() > now);
        self.sent.push_back(Sent {
            ic,
            key,
            since: now,
            taken: None,
        });
    }

    /// `ic` gave `key` back. It answers in order, so it took the presses before
    /// that one.
    pub(crate) fn returned(&mut self, ic: u16, key: &xproto::KeyPressEvent, now: Instant) {
        let Some(at) = self
            .sent
            .iter()
            .position(|sent| sent.ic == ic && is_same(&sent.key, key))
        else {
            return;
        };
        let before: Vec<Sent> = self.sent.drain(..=at).collect();
        let kept = before.into_iter().filter_map(|sent| {
            if sent.ic != ic {
                return Some(sent);
            }
            let took = is_press(&sent.key) && !is_same(&sent.key, key);
            took.then_some(Sent {
                taken: sent.taken.or(Some(now)),
                ..sent
            })
        });
        let kept: Vec<Sent> = kept.collect();
        for sent in kept.into_iter().rev() {
            self.sent.push_front(sent);
        }
    }

    /// `ic` drew or committed something, which its first press not known to be
    /// done with did.
    pub(crate) fn showed(&mut self, ic: u16) {
        if let Some(at) = self
            .sent
            .iter()
            .position(|sent| sent.ic == ic && is_press(&sent.key))
        {
            self.sent.remove(at);
        }
    }

    /// Until when a press has to wait for the forwarded keys, if it has to.
    pub(crate) fn unsettled_until(&self, now: Instant) -> Option<Instant> {
        self.sent
            .iter()
            .map(Sent::settles_at)
            .filter(|at| *at > now)
            .max()
    }

    /// A context that has not answered a press for [`STUCK`].
    pub(crate) fn silent(&self, now: Instant) -> Option<u16> {
        self.sent
            .iter()
            .find(|sent| sent.taken.is_none() && is_press(&sent.key) && sent.settles_at() <= now)
            .map(|sent| sent.ic)
    }

    /// Stops following `ic`'s keys. Returns those it has not answered.
    pub(crate) fn forget_context(&mut self, ic: u16) -> Vec<xproto::KeyPressEvent> {
        let (gone, kept) = std::mem::take(&mut self.sent)
            .into_iter()
            .partition::<VecDeque<_>, _>(|sent| sent.ic == ic);
        self.sent = kept;
        gone.into_iter()
            .filter(|sent| sent.taken.is_none())
            .map(|sent| sent.key)
            .collect()
    }

    /// Drops a closed window's keys.
    pub(crate) fn forget_window(&mut self, window: xproto::Window) {
        self.waiting
            .retain(|waiting| !matches!(&waiting.held, Held::Key(key) if key.event == window));
        self.sent.retain(|sent| sent.key.event != window);
    }

    /// Whether to start a timer that fires at `at`: none fires by then.
    pub(crate) fn needs_timer(&mut self, at: Instant) -> bool {
        let needed = self.timer.is_none_or(|timer| at < timer);
        if needed {
            self.timer = Some(at);
        }
        needed
    }

    /// The timer started for `at` fired.
    pub(crate) fn timer_fired(&mut self, at: Instant) {
        if self.timer == Some(at) {
            self.timer = None;
        }
    }
}

pub(crate) fn is_press(key: &xproto::KeyPressEvent) -> bool {
    key.response_type & 0x7f == xproto::KEY_PRESS_EVENT
}

/// Whether the input method gave back this very key; it keeps the event, but
/// may mark it as sent by a client.
fn is_same(a: &xproto::KeyPressEvent, b: &xproto::KeyPressEvent) -> bool {
    (a.response_type & 0x7f, a.detail, a.time) == (b.response_type & 0x7f, b.detail, b.time)
}

#[cfg(test)]
pub(crate) mod testing {
    use super::Held;
    use std::time::{Duration, Instant};
    use x11rb::protocol::{Event, xinput, xproto};

    pub(crate) const A: xproto::Window = 0x0a00001;
    pub(crate) const B: xproto::Window = 0x0a0000a;
    pub(crate) const S: u8 = 39;
    pub(crate) const DELETE: u8 = 119;

    pub(crate) fn at(t0: Instant, ms: u64) -> Instant {
        t0 + Duration::from_millis(ms)
    }

    pub(crate) fn press(window: xproto::Window, detail: u8) -> xproto::KeyPressEvent {
        xproto::KeyPressEvent {
            response_type: xproto::KEY_PRESS_EVENT,
            detail,
            event: window,
            sequence: 0,
            time: 0,
            root: 0,
            child: 0,
            root_x: 0,
            root_y: 0,
            event_x: 0,
            event_y: 0,
            state: Default::default(),
            same_screen: true,
        }
    }

    pub(crate) fn release(window: xproto::Window, detail: u8) -> xproto::KeyPressEvent {
        xproto::KeyPressEvent {
            response_type: xproto::KEY_RELEASE_EVENT,
            ..press(window, detail)
        }
    }

    pub(crate) fn click(button: u32) -> Held {
        Held::Event(Event::XinputButtonPress(xinput::ButtonPressEvent {
            detail: button,
            ..Default::default()
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::{Held, InputOrder, STUCK, TRAILING, testing::*};
    use std::time::Instant;

    #[test]
    fn a_key_given_back_is_done_with() {
        let mut order = InputOrder::default();
        let t0 = Instant::now();
        order.sent(2, press(A, S), t0);
        assert_eq!(order.unsettled_until(t0), Some(t0 + STUCK));
        order.returned(2, &press(A, S), at(t0, 3));
        assert_eq!(order.unsettled_until(at(t0, 3)), None);
        assert_eq!(order.silent(t0 + STUCK), None);
    }

    /// IBus gives back the release first and then sends what the press did.
    #[test]
    fn a_press_the_input_method_took_has_a_moment_to_show_something() {
        let mut order = InputOrder::default();
        let t0 = Instant::now();
        order.sent(2, press(A, S), t0);
        order.sent(2, release(A, S), t0);
        order.returned(2, &release(A, S), at(t0, 3));
        assert_eq!(order.unsettled_until(at(t0, 3)), Some(at(t0, 3) + TRAILING));
        order.showed(2);
        assert_eq!(order.unsettled_until(at(t0, 4)), None);
    }

    #[test]
    fn a_press_that_showed_nothing_is_not_waited_for_longer() {
        let mut order = InputOrder::default();
        let t0 = Instant::now();
        order.sent(2, press(A, S), t0);
        order.sent(2, release(A, S), t0);
        order.returned(2, &release(A, S), t0);
        assert_eq!(order.unsettled_until(t0 + TRAILING), None);
        // It was answered, so its context is not silent.
        assert_eq!(order.silent(at(t0, 5000)), None);
    }

    #[test]
    fn a_context_that_answers_nothing_is_silent() {
        let mut order = InputOrder::default();
        let t0 = Instant::now();
        order.sent(2, press(A, DELETE), t0);
        order.sent(3, press(B, S), t0);
        order.returned(3, &press(B, S), at(t0, 1));
        assert_eq!(order.silent(at(t0, 499)), None);
        assert_eq!(order.silent(t0 + STUCK), Some(2));
        let keys = order.forget_context(2);
        assert_eq!(
            keys.iter().map(|key| key.detail).collect::<Vec<_>>(),
            [DELETE]
        );
        assert_eq!(order.silent(t0 + STUCK), None);
    }

    #[test]
    fn only_keys_before_a_press_can_go_on() {
        let mut order = InputOrder::default();
        let t0 = Instant::now();
        order.hold(Held::Key(press(A, S)), t0);
        order.hold(Held::Key(press(B, S)), t0);
        order.hold(click(1), t0);
        order.hold(Held::Key(press(A, DELETE)), t0);
        assert!(order.holds_more_than_keys());
        assert_eq!(order.key_windows(), [A, B]);
        assert_eq!(order.take_key(A).map(|key| key.detail), Some(S));
        assert!(order.take_key(A).is_none());
        assert_eq!(order.take_keys().len(), 1);
        assert!(matches!(order.take_first(), Some(Held::Event(_))));
        assert_eq!(order.key_windows(), [A]);
    }

    #[test]
    fn a_closed_window_keeps_no_keys() {
        let mut order = InputOrder::default();
        let t0 = Instant::now();
        order.sent(2, press(A, S), t0);
        order.hold(Held::Key(press(A, S)), t0);
        order.hold(Held::Key(press(B, S)), t0);
        order.forget_window(A);
        assert_eq!(order.unsettled_until(t0), None);
        assert_eq!(order.key_windows(), [B]);
    }

    #[test]
    fn a_timer_is_started_only_if_none_fires_by_then() {
        let mut order = InputOrder::default();
        let t0 = Instant::now();
        assert!(order.needs_timer(at(t0, 500)));
        assert!(!order.needs_timer(at(t0, 500)));
        assert!(order.needs_timer(at(t0, 50)));
        order.timer_fired(at(t0, 500));
        assert!(!order.needs_timer(at(t0, 60)));
        order.timer_fired(at(t0, 50));
        assert!(order.needs_timer(at(t0, 60)));
    }
}
