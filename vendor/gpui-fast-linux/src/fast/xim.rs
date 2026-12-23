// Modified by Longbridge for gpui-fast.
// Modified for Neu Edit: see vendor/README.md.
//! XIM input contexts on X11 (zed-industries/zed#59662).
//!
//! An input context belongs to an opened input method, so `CreateIc` is only
//! valid once the server's `OpenReply` has assigned the input method's id.
//! `XimHandler`'s handshake creates an input context itself when that reply
//! arrives, for the window focus last went to, so a window focused while the
//! handshake is still running leaves the input context to it. Creating one
//! from `FocusIn` before then names input method 0: fcitx5 answers with an
//! `XIM_ERROR` the client cannot parse, and the client drops its XIM
//! connection for the rest of the session, leaving every window without an
//! input method.
//!
//! Each input context also belongs to the window it was created for.
//! Upstream keeps one `XimHandler::window`, which every `FocusIn` and every
//! forwarded key overwrites, and delivers commits and preedits to whatever
//! window that names when they arrive. The server answers a key, a reset or a
//! focus change some time later, often after the focus has moved: a commit of
//! text composed in one window then lands in another (the end of the other
//! window's text, or its cursor), and the first window loses it. Here each
//! `CreateIc` names one window and the reply records which context that window
//! got; commits, preedits, forwarded keys, resets and spot locations all go
//! through that record. `CreateIc` is a synchronous request: a client should
//! wait for its reply or an error before the next one, so only one is sent at
//! a time and the windows that need a context meanwhile wait their turn.
//!
//! A window's keys wait while its context is being created, so they are not
//! composed in another window's context. If a key has waited [`STUCK`]
//! (an input method that does not answer, such as a suspended one), the
//! waiting keys are handled as plain key presses and releases, in order, and
//! so are the keys of windows without a context until the input method
//! answers. The connection is kept, so the input method's later answers still
//! reach their windows, and typing goes through it again once it does. That
//! limit is only a recovery from failure; normal input never waits for a
//! timer. Button presses keep their place among the keys (`fast::xim_order`).
//!
//! If sending to the input method fails, the client drops the connection, as
//! upstream does after an error, and handles the keys still waiting the same
//! way. The key whose sending failed is not handled again: the X request may
//! have been written before the flush failed, so the input method may have it,
//! and handling it again could type it twice. Upstream never connects again
//! after dropping the connection, so the rest of the session goes without an
//! input method, as it does after any other XIM error. A closed window's
//! contexts are destroyed and forgotten, so a late notification reaches no
//! other window.
//!
//! A click while composing, or the focus leaving the window, resets the
//! window's context, and the field keeps what it shows as text. `ResetIc` is a synchronous request too, so by its
//! reply the composition should be over. An input method for which it is
//! (fcitx5) has cleared the preedit by then; what came meanwhile was about the
//! text the field kept, and the window goes on with the same context, which
//! may hold the input mode. One that replies with the preedit still up (IBus)
//! has yet to clear it and to commit, and nothing will tell that commit from
//! the next one typed. So the context stays retired and the window gets a new
//! one. What a retired context sends goes to the text the field kept
//! (`fast::left_composition`). A window's retired contexts are destroyed when
//! it retires another; a commit that crosses that is dropped, as the field
//! already shows the text. The window's keys wait for the reply and the new
//! context as described above.

use std::collections::VecDeque;
use std::rc::Rc;
use std::time::Instant;

use anyhow::Context as _;
use gpui_util::ResultExt as _;
use x11rb::{
    protocol::{Event, xproto},
    xcb_ffi::XCBConnection,
};
use xim::{AHashMap, AttributeName, Client, ClientError, InputStyle, x11rb::X11rbClient};

use crate::fast::left_composition::{Field, LeftComposition};
use crate::fast::xim_order::{Held, InputOrder, STUCK, is_press};
use crate::linux::{X11Client, X11ClientState, X11WindowStatePtr, XimCallbackEvent, XimHandler};

type Left = LeftComposition<gpui::FocusId>;

/// Whether the XIM handshake has created its input context, so that a focused
/// window may create its own.
pub(crate) fn is_handshake_complete(handler: Option<&XimHandler>) -> bool {
    handler.is_some_and(|handler| handler.connected)
}

/// The window each input context was created for, kept on `XimHandler`.
#[derive(Default)]
pub(crate) struct InputContexts {
    /// The `CreateIc` waiting for its reply: `Some(window)`, or `None` when it
    /// names no window (a handshake before any focus) or its window closed.
    in_flight: Option<Option<xproto::Window>>,
    /// Windows that need a context, in order, not asked for yet.
    waiting: VecDeque<xproto::Window>,
    /// The window each input context was created for.
    owners: AHashMap<u16, xproto::Window>,
    /// Each window's input context, which gets its keys.
    current: AHashMap<xproto::Window, u16>,
    /// What clicks left of the compositions of retired contexts, which still
    /// have an owner but get no more keys.
    left: AHashMap<u16, Option<Left>>,
    /// The windows whose click's `ResetIc` has not been answered, with the
    /// context and whether its preedit has been cleared since.
    resetting: AHashMap<xproto::Window, (u16, bool)>,
    /// The keys, and what waits for them, not done with yet.
    pub(crate) order: InputOrder,
    /// Whether keys waited [`STUCK`] for the request in flight: until its
    /// reply, keys of windows without a context do not wait.
    overdue: bool,
}

/// What to do next about what is held in `InputContexts::order`.
pub(crate) enum Step {
    /// Forward the key to the input context.
    Forward(u16, xproto::KeyPressEvent),
    /// Ask for the window's input context.
    Create(xproto::Window),
    /// Handle the keys without the input method, which does not answer.
    Plain(Vec<xproto::KeyPressEvent>),
    /// Go on with what waited for the keys before it: they are done with.
    Next(Held),
    /// Nothing can go on before this, unless the input method answers.
    Wait(Instant),
    Idle,
}

impl InputContexts {
    /// Notes the handshake's `CreateIc`, for the window focus last went to (0
    /// for none yet).
    pub(crate) fn begin_handshake(&mut self, window: xproto::Window) {
        self.in_flight = Some((window != 0).then_some(window));
    }

    /// Asks for a context for `window`. Returns whether to send the request
    /// now; otherwise it waits for the one in flight. A window already asked
    /// for is not asked for twice, and one with a context keeps it: a new one,
    /// coming late, would take over from a composition begun meanwhile. One
    /// waiting for a reset may get its context back.
    pub(crate) fn request(&mut self, window: xproto::Window) -> bool {
        if self.current.contains_key(&window) || self.resetting.contains_key(&window) {
            return false;
        }
        if self.in_flight.is_none() {
            self.in_flight = Some(Some(window));
            return true;
        }
        if self.in_flight != Some(Some(window)) && !self.waiting.contains(&window) {
            self.waiting.push_back(window);
        }
        false
    }

    /// The request could not be sent.
    pub(crate) fn request_failed(&mut self) {
        self.in_flight = None;
    }

    /// Records the context a `CreateIcReply` gives; the input method answers
    /// again. An id the server hands out again means the new context from then
    /// on. Returns the window, or `None`
    /// when the request named none or its window closed, and the context
    /// should be destroyed.
    pub(crate) fn created(&mut self, ic: u16) -> Option<xproto::Window> {
        self.overdue = false;
        let Some(window) = self.in_flight.take().flatten() else {
            self.owners.remove(&ic);
            self.left.remove(&ic);
            return None;
        };
        self.left.remove(&ic);
        self.owners.insert(ic, window);
        self.current.insert(window, ic);
        Some(window)
    }

    /// Takes what can go on at `now`. `is_composing` tells whether a context
    /// shows a preedit.
    pub(crate) fn step(&mut self, now: Instant, is_composing: impl Fn(u16) -> bool) -> Step {
        let since = match self.order.first() {
            None => return Step::Idle,
            Some((Held::Event(_) | Held::Call(_), _)) => {
                return self.step_past_keys(now, is_composing);
            }
            Some((Held::Key(_), since)) => since,
        };
        let windows = self.order.key_windows();
        for window in &windows {
            if let Some(ic) = self.input_context(*window)
                && let Some(key) = self.order.take_key(*window)
            {
                return Step::Forward(ic, key);
            }
        }
        for window in windows {
            if self.request(window) {
                return Step::Create(window);
            }
        }
        if self.overdue || since + STUCK <= now {
            self.overdue = true;
            return Step::Plain(self.order.take_keys());
        }
        Step::Wait(since + STUCK)
    }

    /// `step` with something other than a key first. If the input method does not answer
    /// the keys before it, they are handled without it, while the focus is
    /// still where they were typed, and their context is given up, so that it
    /// cannot return or compose them later. While it is composing they were
    /// meant for the composition, which a press ends as shown.
    fn step_past_keys(&mut self, now: Instant, is_composing: impl Fn(u16) -> bool) -> Step {
        if let Some(until) = self.order.unsettled_until(now) {
            return Step::Wait(until);
        }
        while let Some(ic) = self.order.silent(now) {
            let keys = self.order.forget_context(ic);
            if !is_composing(ic) {
                self.give_up(ic);
                return Step::Plain(keys);
            }
        }
        match self.order.take_first() {
            Some(held) => Step::Next(held),
            None => Step::Idle,
        }
    }

    /// Retires a context that does not answer, with nothing left to settle, and
    /// has its window ask for another, for when it does.
    fn give_up(&mut self, ic: u16) {
        let Some(window) = self
            .owner(ic)
            .filter(|window| self.input_context(*window) == Some(ic))
        else {
            return;
        };
        self.current.remove(&window);
        self.left.insert(ic, None);
        self.overdue = true;
        self.waiting.push_back(window);
    }

    /// The next window to ask for a context, now that none is in flight.
    pub(crate) fn next_request(&mut self) -> Option<xproto::Window> {
        if self.in_flight.is_some() {
            return None;
        }
        let window = self.waiting.pop_front()?;
        self.in_flight = Some(Some(window));
        Some(window)
    }

    /// The window `ic` was created for.
    pub(crate) fn owner(&self, ic: u16) -> Option<xproto::Window> {
        self.owners.get(&ic).copied()
    }

    /// The context that gets `window`'s keys.
    pub(crate) fn input_context(&self, window: xproto::Window) -> Option<u16> {
        self.current.get(&window).copied()
    }

    /// Retires `ic`, which a click reset, with what the click left, until
    /// `reset_answered` at least. Returns the contexts `window` retired
    /// before, which the caller destroys.
    pub(crate) fn retire(
        &mut self,
        window: xproto::Window,
        ic: u16,
        left: Option<Left>,
    ) -> Vec<u16> {
        let older: Vec<u16> = self
            .left
            .keys()
            .filter(|older| **older != ic && self.owner(**older) == Some(window))
            .copied()
            .collect();
        for older in &older {
            self.left.remove(older);
            self.owners.remove(older);
        }
        self.current.remove(&window);
        self.order.forget_context(ic);
        self.left.insert(ic, left);
        self.resetting.insert(window, (ic, false));
        older
    }

    /// Notes a preedit `ic` draws, for `reset_answered`.
    fn drew(&mut self, ic: u16, text: &str) {
        for (resetting, cleared) in self.resetting.values_mut() {
            if *resetting == ic {
                *cleared = text.is_empty();
            }
        }
    }

    /// The input method answered `ic`'s reset. Returns the window that waited
    /// for it, which has `ic` back if the composition is over, and needs a new
    /// context if not.
    pub(crate) fn reset_answered(&mut self, ic: u16) -> Option<xproto::Window> {
        let (window, cleared) = self
            .resetting
            .iter()
            .find(|(_, (resetting, _))| *resetting == ic)
            .map(|(window, (_, cleared))| (*window, *cleared))?;
        self.resetting.remove(&window);
        if cleared {
            self.left.remove(&ic);
            self.current.insert(window, ic);
            self.overdue = false;
        }
        Some(window)
    }

    /// Whether a click retired `ic`.
    pub(crate) fn is_retired(&self, ic: u16) -> bool {
        self.left.contains_key(&ic)
    }

    /// Forgets a closed window, dropping its held keys. Returns its
    /// contexts, which the caller destroys; notifications they still send are
    /// dropped, even if another window gets the same id.
    pub(crate) fn forget(&mut self, window: xproto::Window) -> Vec<u16> {
        if self.in_flight == Some(Some(window)) {
            self.in_flight = Some(None);
        }
        self.waiting.retain(|waiting| *waiting != window);
        self.current.remove(&window);
        self.resetting.remove(&window);
        self.order.forget_window(window);
        let closed: Vec<u16> = self
            .owners
            .iter()
            .filter(|(_, owner)| **owner == window)
            .map(|(ic, _)| *ic)
            .collect();
        for ic in &closed {
            self.owners.remove(ic);
            self.left.remove(ic);
        }
        closed
    }
}

/// The preedits input contexts show, by window, kept on `X11ClientState` next
/// to upstream's `composing`, which says whether there is any.
#[derive(Default)]
pub(crate) struct Compositions(Vec<Composition>);

struct Composition {
    window: xproto::Window,
    ic: u16,
    shown: String,
}

impl Compositions {
    /// Notes the preedit `ic` shows in `window`. Returns whether to draw it: an
    /// empty one only ends `ic`'s own composition, since a field would apply it
    /// to its selection when nothing is marked.
    fn draw(&mut self, window: xproto::Window, ic: u16, text: &str) -> bool {
        if text.is_empty() {
            return self.end(window, ic);
        }
        self.0.retain(|composition| composition.window != window);
        self.0.push(Composition {
            window,
            ic,
            shown: text.to_string(),
        });
        true
    }

    /// Ends `ic`'s composition in `window`, and no other context's. Returns
    /// whether there was one.
    fn end(&mut self, window: xproto::Window, ic: u16) -> bool {
        let before = self.0.len();
        self.0
            .retain(|composition| (composition.window, composition.ic) != (window, ic));
        self.0.len() != before
    }

    fn shows(&self, ic: u16) -> bool {
        self.0.iter().any(|composition| composition.ic == ic)
    }

    fn take(&mut self, window: xproto::Window) -> Option<Composition> {
        let at = self
            .0
            .iter()
            .position(|composition| composition.window == window)?;
        Some(self.0.remove(at))
    }
}

/// `xim_handle_preedit`: whether to draw the preedit `ic` sent for `window`.
/// A retired context's belongs to a composition that is text by now.
pub(crate) fn draws_preedit(
    state: &mut X11ClientState,
    window: xproto::Window,
    ic: u16,
    text: &str,
) -> bool {
    let retired = state
        .xim_handler
        .as_ref()
        .is_some_and(|handler| handler.fast_contexts.is_retired(ic));
    let draws = !retired && state.fast_compositions.draw(window, ic, text);
    state.composing = !state.fast_compositions.0.is_empty();
    draws
}

/// `xim_handle_commit`: `ic`'s composition in `window` ends.
pub(crate) fn end_composition(state: &mut X11ClientState, window: xproto::Window, ic: u16) {
    state.fast_compositions.end(window, ic);
    state.composing = !state.fast_compositions.0.is_empty();
}

/// Takes `window`'s composition, of whatever context.
fn take_composition(state: &mut X11ClientState, window: xproto::Window) -> Option<Composition> {
    let composition = state.fast_compositions.take(window);
    state.composing = !state.fast_compositions.0.is_empty();
    composition
}

/// Whether an input context shows a preedit in `window`. A press in another
/// window leaves the composition to the composing window's `FocusOut`.
pub(crate) fn is_composing(state: &X11ClientState, window: xproto::Window) -> bool {
    state
        .fast_compositions
        .0
        .iter()
        .any(|composition| composition.window == window)
}

/// The context that gets `window`'s keys, if it has been created.
pub(crate) fn input_context(handler: &XimHandler, window: xproto::Window) -> Option<u16> {
    handler.fast_contexts.input_context(window)
}

/// The context `update_ime_position` moves the spot of: `window`'s, which
/// `skips_position` has checked it has.
pub(crate) fn position_context(handler: &XimHandler, window: xproto::Window) -> u16 {
    input_context(handler, window).unwrap_or(handler.ic_id)
}

/// Whether `update_ime_position` skips `window`: it is composing, or has no
/// input context yet. Before the handshake there is none, so this also keeps
/// the request from naming input context 0, which fcitx5 rejects.
pub(crate) fn skips_position(state: &X11ClientState, window: xproto::Window) -> bool {
    is_composing(state, window)
        || state
            .xim_handler
            .as_ref()
            .and_then(|handler| input_context(handler, window))
            .is_none()
}

/// Sends `CreateIc` for `window`, with `attributes` or the plain ones.
fn send_create<C: Client>(
    client: &mut C,
    input_method_id: u16,
    window: xproto::Window,
    attributes: Option<Vec<xim::Attribute>>,
) -> Result<(), ClientError> {
    let attributes = attributes.unwrap_or_else(|| {
        client
            .build_ic_attributes()
            .push(AttributeName::InputStyle, InputStyle::PREEDIT_CALLBACKS)
            .push(AttributeName::ClientWindow, window)
            .push(AttributeName::FocusWindow, window)
            .build()
    });
    client.create_ic(input_method_id, attributes)
}

/// `enable_ime`'s `CreateIc` for `handler.window`, with `attributes`; it waits
/// for the request in flight, if any, and then goes with plain attributes.
pub(crate) fn create_ic(
    ximc: &mut X11rbClient<Rc<XCBConnection>>,
    handler: &mut XimHandler,
    attributes: Vec<xim::Attribute>,
) {
    if handler.fast_contexts.request(handler.window)
        && send_create(ximc, handler.im_id, handler.window, Some(attributes))
            .log_err()
            .is_none()
    {
        handler.fast_contexts.request_failed();
    }
}

/// `XimHandler::handle_create_ic`: records the context for the window its
/// request named, and sends the next request. `advance` then forwards the keys
/// that waited for it.
pub(crate) fn handle_create_ic<C: Client<XEvent = xproto::KeyPressEvent>>(
    handler: &mut XimHandler,
    client: &mut C,
    input_method_id: u16,
    input_context_id: u16,
) -> Result<(), ClientError> {
    handler.connected = true;
    handler.ic_id = input_context_id;
    if handler.fast_contexts.created(input_context_id).is_none() {
        client.destroy_ic(input_method_id, input_context_id)?;
    }
    if let Some(window) = handler.fast_contexts.next_request() {
        send_create(client, input_method_id, window, None)?;
    }
    Ok(())
}

/// `XimHandler::handle_reset_ic`: the window whose click reset `ic` goes on
/// with it, or asks for a new context.
pub(crate) fn handle_reset_ic<C: Client<XEvent = xproto::KeyPressEvent>>(
    handler: &mut XimHandler,
    client: &mut C,
    ic: u16,
) -> Result<(), ClientError> {
    let Some(window) = handler.fast_contexts.reset_answered(ic) else {
        return Ok(());
    };
    if handler.fast_contexts.request(window) {
        send_create(client, handler.im_id, window, None)
    } else {
        Ok(())
    }
}

/// `XimHandler::handle_commit`: the text goes to the window the context was
/// created for, never to another one.
pub(crate) fn handle_commit(handler: &mut XimHandler, ic: u16, text: &str) {
    handler.fast_contexts.order.showed(ic);
    match handler.fast_contexts.owner(ic) {
        Some(window) => {
            handler.last_callback_event = Some(XimCallbackEvent::XimCommitEvent(
                window,
                ic,
                String::from(text),
            ));
        }
        None => log::warn!("XIM: dropping a commit from an unknown input context {ic}"),
    }
}

/// `XimHandler::handle_preedit_draw`, delivered as `handle_commit` is.
pub(crate) fn handle_preedit_draw(handler: &mut XimHandler, ic: u16, text: &str) {
    handler.fast_contexts.drew(ic, text);
    handler.fast_contexts.order.showed(ic);
    match handler.fast_contexts.owner(ic) {
        Some(window) => {
            handler.last_callback_event = Some(XimCallbackEvent::XimPreeditEvent(
                window,
                ic,
                String::from(text),
            ));
        }
        None => log::warn!("XIM: dropping a preedit from an unknown input context {ic}"),
    }
}

fn take_xim(state: &mut X11ClientState) -> Option<(X11rbClient<Rc<XCBConnection>>, XimHandler)> {
    let ximc = state.ximc.take()?;
    match state.xim_handler.take() {
        Some(handler) => Some((ximc, handler)),
        None => {
            state.ximc = Some(ximc);
            None
        }
    }
}

/// `XimHandler::handle_forward_event`: `ic` gives `key` back. Returns whether to
/// handle it. A press from a retired context belongs to a composition that is
/// over, or was handled when the input method did not answer.
pub(crate) fn takes_back(handler: &mut XimHandler, ic: u16, key: &xproto::KeyPressEvent) -> bool {
    let contexts = &mut handler.fast_contexts;
    contexts.order.returned(ic, key, Instant::now());
    !(is_press(key) && contexts.is_retired(ic))
}

/// `xim_handle_event`: takes keys, and button presses, changes of the focus and
/// requests to close a window with what follows them, to handle or forward them
/// in order. Returns any other event.
pub(crate) fn hold(client: &X11Client, event: Event) -> Option<Event> {
    {
        let mut state = client.0.borrow_mut();
        let close = state.atoms.WM_DELETE_WINDOW;
        let Some(handler) = state.xim_handler.as_mut() else {
            return Some(event);
        };
        let order = &mut handler.fast_contexts.order;
        let held = match event {
            Event::KeyPress(key) | Event::KeyRelease(key) => Held::Key(key),
            Event::XinputButtonPress(_) | Event::FocusIn(_) | Event::FocusOut(_) => {
                Held::Event(event)
            }
            Event::ClientMessage(message) if message.data.as_data32()[0] == close => {
                Held::Event(event)
            }
            Event::XinputButtonRelease(_) | Event::XinputMotion(_)
                if order.holds_more_than_keys() =>
            {
                Held::Event(event)
            }
            event => return Some(event),
        };
        order.hold(held, Instant::now());
    }
    advance(client);
    None
}

/// Forwards and handles what is held, in order, as far as it can go on now:
/// after a new event, an answer of the input method, or a timer. If sending
/// fails, the connection is dropped; the key is not handled again, as the
/// input method may have it.
pub(crate) fn advance(client: &X11Client) {
    loop {
        let now = Instant::now();
        let step = {
            let mut state = client.0.borrow_mut();
            let state = &mut *state;
            let compositions = &state.fast_compositions;
            let Some(handler) = state.xim_handler.as_mut() else {
                return;
            };
            handler.fast_contexts.step(now, |ic| compositions.shows(ic))
        };
        match step {
            Step::Forward(ic, key) => {
                let sent = with_xim(client, |ximc, handler| {
                    ximc.forward_event(handler.im_id, ic, xim::ForwardEventFlag::empty(), &key)
                        .context("X11: Failed to forward XIM event")
                        .log_err()?;
                    handler.fast_contexts.order.sent(ic, key, now);
                    Some(())
                });
                if sent.is_none() {
                    return drop_connection(client);
                }
            }
            Step::Create(window) => {
                let sent = with_xim(client, |ximc, handler| {
                    send_create(ximc, handler.im_id, window, None).log_err()
                });
                if sent.is_none() {
                    return drop_connection(client);
                }
            }
            Step::Plain(keys) => {
                log::warn!(
                    "XIM: no answer after {STUCK:?}; \
                     typing without the input method until it answers"
                );
                let sent = with_xim(client, |ximc, handler| {
                    match handler.fast_contexts.next_request() {
                        Some(window) => send_create(ximc, handler.im_id, window, None).log_err(),
                        None => Some(()),
                    }
                });
                for key in keys {
                    Held::Key(key).run(|event| {
                        client.handle_event(event);
                    });
                }
                if sent.is_none() {
                    return drop_connection(client);
                }
            }
            Step::Next(held) => held.run(|event| {
                client.handle_event(event);
            }),
            Step::Wait(until) => return wait(client, until),
            Step::Idle => return,
        }
    }
}

fn with_xim<T>(
    client: &X11Client,
    f: impl FnOnce(&mut X11rbClient<Rc<XCBConnection>>, &mut XimHandler) -> Option<T>,
) -> Option<T> {
    let (mut ximc, mut handler) = take_xim(&mut client.0.borrow_mut())?;
    let result = f(&mut ximc, &mut handler);
    let mut state = client.0.borrow_mut();
    state.ximc = Some(ximc);
    state.xim_handler = Some(handler);
    result
}

/// Advances at `until`, unless a timer does before.
fn wait(client: &X11Client, until: Instant) {
    let needed = client
        .0
        .borrow_mut()
        .xim_handler
        .as_mut()
        .is_some_and(|handler| handler.fast_contexts.order.needs_timer(until));
    if !needed {
        return;
    }
    let executor = client
        .0
        .borrow()
        .common
        .borrow()
        .foreground_executor
        .clone();
    let timer = executor
        .background_executor()
        .timer(until.saturating_duration_since(Instant::now()));
    let state = Rc::downgrade(&client.0);
    executor
        .spawn(async move {
            timer.await;
            let Some(state) = state.upgrade() else {
                return;
            };
            let client = X11Client(state);
            if let Some(handler) = client.0.borrow_mut().xim_handler.as_mut() {
                handler.fast_contexts.order.timer_fired(until);
            }
            advance(&client);
        })
        .detach();
}

/// `X11Client::reset_ime`: resets the input context composing in `window`, or
/// else the one that gets its keys, which ends its composition, and only that
/// window's.
pub(crate) fn reset_ime(client: &X11Client, window: xproto::Window) {
    let mut state = client.0.borrow_mut();
    let composing = take_composition(&mut state, window).map(|composition| composition.ic);
    let ic = composing.or_else(|| {
        let handler = state.xim_handler.as_ref()?;
        input_context(handler, window)
    });
    if let Some(ic) = ic {
        reset_ic(&mut state, ic);
    }
}

/// Returns whether the request was sent.
fn reset_ic(state: &mut X11ClientState, ic: u16) -> bool {
    let im = state.xim_handler.as_ref().map(|handler| handler.im_id);
    if let (Some(im), Some(ximc)) = (im, state.ximc.as_mut()) {
        ximc.reset_ic(im, ic).log_err().is_some()
    } else {
        false
    }
}

/// A press in `window`, its `FocusOut`, a request to close it, or the app
/// (`fast::input_order`), while it composes: the composition
/// ends as the text it shows, and its input context is retired. Deleting that
/// text on `FocusOut`, as upstream does, loses it with an input method that
/// commits nothing on reset (fcitx5). A field that reports no marked text keeps
/// nothing to match a late commit with, so its context stays. Returns false if
/// `window` was not composing.
pub(crate) fn leave_composition(
    client: &X11Client,
    window: xproto::Window,
    target: &X11WindowStatePtr,
) -> bool {
    let Some(Composition { ic, shown, .. }) = take_composition(&mut client.0.borrow_mut(), window)
    else {
        return false;
    };
    let sent = reset_ic(&mut client.0.borrow_mut(), ic);
    let Some(left) = target.handle_ime_leave(shown) else {
        return true;
    };
    let Some((mut ximc, mut handler)) = take_xim(&mut client.0.borrow_mut()) else {
        return true;
    };
    for older in handler.fast_contexts.retire(window, ic, Some(left)) {
        ximc.destroy_ic(handler.im_id, older).log_err();
    }
    {
        let mut state = client.0.borrow_mut();
        state.ximc = Some(ximc);
        state.xim_handler = Some(handler);
    }
    if !sent {
        drop_connection(client);
    }
    true
}

/// `xim_handle_commit`: settles a commit from a context a click retired
/// against the text its field kept. Returns false for any other context's.
pub(crate) fn settle_left(
    client: &X11Client,
    window: xproto::Window,
    ic: u16,
    text: &str,
    target: &X11WindowStatePtr,
) -> bool {
    let take = |left: Option<Left>| -> Option<Option<Left>> {
        let mut state = client.0.borrow_mut();
        let contexts = &mut state.xim_handler.as_mut()?.fast_contexts;
        let slot = contexts.left.get_mut(&ic)?;
        Some(std::mem::replace(slot, left))
    };
    let Some(left) = take(None) else {
        return false;
    };
    if let Some(mut left) = left {
        if let Some(text) = left.commit(text)
            && !target.handle_ime_replace_left(&mut left, text)
        {
            log::warn!("XIM: {window:#x} keeps the text it showed before a click");
        }
        take(Some(left));
    }
    true
}

impl Field for gpui::PlatformInputHandler {
    type Id = gpui::FocusId;

    fn id(&self) -> Option<gpui::FocusId> {
        self.focus_id()
    }

    fn marked(&mut self) -> Option<std::ops::Range<usize>> {
        self.marked_text_range()
    }

    fn unmark(&mut self) {
        self.unmark_text();
    }

    fn len(&mut self) -> Option<usize> {
        self.text_length_utf16()
    }

    fn text(&mut self, range: std::ops::Range<usize>) -> Option<String> {
        self.text_for_range(range, &mut None)
    }

    fn selection(&mut self) -> Option<std::ops::Range<usize>> {
        self.selected_text_range(true)
            .map(|selection| selection.range)
    }

    fn select(&mut self, range: std::ops::Range<usize>) {
        self.set_selected_text_range(range);
    }

    fn replace(&mut self, range: std::ops::Range<usize>, text: &str) {
        self.replace_text_in_range(Some(range), text);
    }
}

/// Forgets a closed window: destroys its input contexts, drops its queued keys
/// and its preedit state.
pub(crate) fn forget_window(state: &mut X11ClientState, window: xproto::Window) {
    take_composition(state, window);
    let Some(handler) = state.xim_handler.as_mut() else {
        return;
    };
    let closed = handler.fast_contexts.forget(window);
    let im = handler.im_id;
    if let Some(ximc) = state.ximc.as_mut() {
        for ic in closed {
            ximc.destroy_ic(im, ic).log_err();
        }
    }
}

/// Drops the XIM connection after an error, as upstream does, and handles what
/// is still held, in order, the keys as plain presses and releases.
pub(crate) fn drop_connection(client: &X11Client) {
    let handler = {
        let mut state = client.0.borrow_mut();
        state.ximc.take();
        state.xim_handler.take()
    };
    for held in handler
        .into_iter()
        .flat_map(|handler| handler.fast_contexts.order.into_held())
    {
        held.run(|event| {
            client.handle_event(event);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{Compositions, InputContexts, Step, is_handshake_complete};
    use crate::fast::xim_order::{
        Held, STUCK, is_press,
        testing::{A, B, DELETE, S, at, click, press, release},
    };
    use crate::linux::XimHandler;
    use std::time::Instant;
    use x11rb::protocol::{Event, xproto};

    fn hold(contexts: &mut InputContexts, key: xproto::KeyPressEvent, now: Instant) {
        contexts.order.hold(Held::Key(key), now);
    }

    fn step(contexts: &mut InputContexts, now: Instant) -> Step {
        contexts.step(now, |_| false)
    }

    /// What `step` does next, by kind, keycode and window.
    fn does(contexts: &mut InputContexts, now: Instant) -> String {
        let name = |key: &xproto::KeyPressEvent| {
            let kind = if is_press(key) { "press" } else { "release" };
            format!("{kind} {} in {:#x}", key.detail, key.event)
        };
        match step(contexts, now) {
            Step::Forward(ic, key) => {
                contexts.order.sent(ic, key, now);
                format!("{} to {ic}", name(&key))
            }
            Step::Create(window) => format!("create {window:#x}"),
            Step::Plain(keys) => {
                let keys: Vec<_> = keys.iter().map(name).collect();
                format!("plain {}", keys.join(", "))
            }
            Step::Next(Held::Event(Event::XinputButtonPress(event))) => {
                format!("click {}", event.detail)
            }
            Step::Next(Held::Call(call)) => {
                call();
                "call".into()
            }
            Step::Next(_) => "event".into(),
            Step::Wait(until) => format!("wait {}", (until - now).as_millis()),
            Step::Idle => "idle".into(),
        }
    }

    /// A context `ic` for `window`, in use.
    fn with_context(contexts: &mut InputContexts, window: xproto::Window, ic: u16) {
        contexts.request(window);
        contexts.created(ic);
    }

    #[test]
    fn focus_waits_for_the_handshake() {
        assert!(!is_handshake_complete(None));
        assert!(!is_handshake_complete(Some(&XimHandler::new())));
    }

    #[test]
    fn focus_creates_an_input_context_after_the_handshake() {
        let mut handler = XimHandler::new();
        handler.connected = true;
        assert!(is_handshake_complete(Some(&handler)));
    }

    #[test]
    fn a_context_belongs_to_the_window_its_request_named() {
        let mut contexts = InputContexts::default();
        assert!(contexts.request(A));
        // Focus moved to B while A's request was in flight: B waits its turn,
        // and A's context still belongs to A.
        assert!(!contexts.request(B));
        assert_eq!(contexts.created(2), Some(A));
        assert_eq!(contexts.next_request(), Some(B));
        assert_eq!(contexts.created(3), Some(B));
        assert_eq!(contexts.next_request(), None);
        assert_eq!(contexts.owner(2), Some(A));
        assert_eq!(contexts.owner(3), Some(B));
        assert_eq!(contexts.input_context(A), Some(2));
        assert_eq!(contexts.input_context(B), Some(3));
    }

    #[test]
    fn only_one_request_is_in_flight_and_a_window_is_asked_for_once() {
        let mut contexts = InputContexts::default();
        assert!(contexts.request(A));
        assert!(!contexts.request(A));
        assert!(!contexts.request(B));
        assert!(!contexts.request(B));
        assert_eq!(contexts.next_request(), None);
        assert_eq!(contexts.created(2), Some(A));
        assert_eq!(contexts.next_request(), Some(B));
        assert_eq!(contexts.next_request(), None);
    }

    #[test]
    fn a_request_that_could_not_be_sent_lets_the_next_one_go() {
        let mut contexts = InputContexts::default();
        assert!(contexts.request(A));
        contexts.request_failed();
        assert!(contexts.request(B));
    }

    #[test]
    fn a_handshake_before_any_focus_makes_a_context_to_destroy() {
        let mut contexts = InputContexts::default();
        contexts.begin_handshake(0);
        assert!(!contexts.request(A));
        assert_eq!(contexts.created(1), None);
        assert_eq!(contexts.owner(1), None);
        assert_eq!(contexts.next_request(), Some(A));
        assert_eq!(contexts.created(2), Some(A));
    }

    #[test]
    fn a_handshake_after_focus_makes_the_window_a_context() {
        let mut contexts = InputContexts::default();
        contexts.begin_handshake(A);
        assert_eq!(contexts.created(1), Some(A));
        assert_eq!(contexts.input_context(A), Some(1));
    }

    #[test]
    // Focus comes back to a window whose context may be composing.
    fn a_window_keeps_its_context_when_focus_returns() {
        let mut contexts = InputContexts::default();
        contexts.request(A);
        contexts.created(2);
        assert!(!contexts.request(A));
        assert_eq!(contexts.next_request(), None);
        assert_eq!(contexts.input_context(A), Some(2));
        // Nor does it ask while another window's request is in flight.
        contexts.request(B);
        assert!(!contexts.request(A));
        assert_eq!(contexts.created(3), Some(B));
        assert_eq!(contexts.next_request(), None);
    }

    #[test]
    fn an_unknown_context_has_no_window() {
        let contexts = InputContexts::default();
        assert_eq!(contexts.owner(7), None);
        assert_eq!(contexts.input_context(A), None);
    }

    #[test]
    fn a_closed_window_is_forgotten() {
        let mut contexts = InputContexts::default();
        contexts.request(A);
        contexts.created(2);
        contexts.request(B);
        contexts.created(3);
        contexts.retire(A, 2, None);
        contexts.reset_answered(2);
        assert!(contexts.request(A));
        hold(&mut contexts, press(A, S), Instant::now());
        let mut closed = contexts.forget(A);
        closed.sort();
        assert_eq!(closed, [2]);
        assert_eq!(contexts.owner(2), None);
        assert_eq!(contexts.input_context(A), None);
        assert!(contexts.order.first().is_none());
        // The context A asked for before it closed comes back to be destroyed,
        // and B's is untouched.
        assert_eq!(contexts.created(5), None);
        assert_eq!(contexts.owner(5), None);
        assert_eq!(contexts.owner(3), Some(B));
    }

    #[test]
    fn a_closed_window_stops_waiting_for_a_context() {
        let mut contexts = InputContexts::default();
        contexts.request(A);
        contexts.request(B);
        contexts.forget(B);
        contexts.created(2);
        assert_eq!(contexts.next_request(), None);
    }

    #[test]
    fn a_reused_id_means_the_new_context() {
        let mut contexts = InputContexts::default();
        contexts.request(A);
        contexts.created(2);
        contexts.forget(A);
        contexts.request(B);
        assert_eq!(contexts.created(2), Some(B));
        assert_eq!(contexts.owner(2), Some(B));
    }

    #[test]
    fn a_retired_context_keeps_its_window_and_gets_no_keys() {
        let mut contexts = InputContexts::default();
        contexts.request(A);
        contexts.created(2);
        assert!(contexts.retire(A, 2, None).is_empty());
        assert!(contexts.is_retired(2));
        assert_eq!(contexts.owner(2), Some(A));
        assert_eq!(contexts.input_context(A), None);
        // IBus: the preedit is still up at the reply, so more will come.
        assert!(!contexts.request(A));
        assert_eq!(contexts.reset_answered(2), Some(A));
        assert!(contexts.is_retired(2));
        assert!(contexts.request(A));
        assert_eq!(contexts.created(3), Some(A));
        assert_eq!(contexts.input_context(A), Some(3));
        assert!(!contexts.is_retired(3));
    }

    /// A click in A, then focus and a key in B before A's reply.
    #[test]
    fn a_reply_after_a_click_leaves_another_window_keys_waiting() {
        let mut contexts = InputContexts::default();
        let now = Instant::now();
        contexts.request(A);
        contexts.created(2);
        contexts.retire(A, 2, None);
        contexts.reset_answered(2);
        assert!(contexts.request(A));
        assert!(!contexts.request(B));
        hold(&mut contexts, press(B, S), now);
        assert_eq!(contexts.created(3), Some(A));
        assert_eq!(does(&mut contexts, now), "create 0xa0000a");
        assert_eq!(does(&mut contexts, now), "wait 500");
        assert_eq!(contexts.created(4), Some(B));
        assert_eq!(does(&mut contexts, now), "press 39 in 0xa0000a to 4");
    }

    #[test]
    fn a_context_whose_composition_is_over_at_the_reply_is_used_again() {
        let mut contexts = InputContexts::default();
        let now = Instant::now();
        contexts.request(A);
        contexts.created(2);
        contexts.retire(A, 2, None);
        hold(&mut contexts, press(A, S), now);
        // A preedit already on its way does not end the composition.
        contexts.drew(2, "");
        contexts.drew(2, "か");
        contexts.drew(2, "");
        assert!(contexts.is_retired(2));
        assert_eq!(contexts.reset_answered(2), Some(A));
        assert!(!contexts.is_retired(2));
        assert_eq!(contexts.input_context(A), Some(2));
        assert_eq!(does(&mut contexts, now), "press 39 in 0xa00001 to 2");
        // Only the click's reset counts, not one for a focus change.
        assert_eq!(contexts.reset_answered(2), None);
    }

    #[test]
    fn a_window_closed_before_the_reply_gets_nothing() {
        let mut contexts = InputContexts::default();
        contexts.request(A);
        contexts.created(2);
        contexts.retire(A, 2, None);
        assert_eq!(contexts.forget(A), [2]);
        assert_eq!(contexts.reset_answered(2), None);
        assert_eq!(contexts.input_context(A), None);
    }

    #[test]
    fn a_window_keeps_one_retired_context() {
        let mut contexts = InputContexts::default();
        for (window, ic) in [(A, 2), (B, 3)] {
            contexts.request(window);
            contexts.created(ic);
            contexts.retire(window, ic, None);
            contexts.reset_answered(ic);
        }
        contexts.request(A);
        contexts.created(4);
        assert_eq!(contexts.retire(A, 4, None), [2]);
        // A commit that crossed the destruction has no window to go to.
        assert_eq!(contexts.owner(2), None);
        assert!(contexts.is_retired(3));
        let mut closed = contexts.forget(A);
        closed.sort();
        assert_eq!(closed, [4]);
        assert!(!contexts.is_retired(4));
    }

    #[test]
    fn a_context_ends_only_its_own_composition() {
        let mut compositions = Compositions::default();
        assert!(compositions.draw(A, 2, "か"));
        assert!(compositions.draw(B, 3, "さ"));
        // An older context's messages leave A's composition alone.
        assert!(!compositions.draw(A, 1, ""));
        assert!(!compositions.end(A, 1));
        assert!(!compositions.draw(A, 3, ""));
        assert!(compositions.draw(A, 2, ""));
        // Nothing is composing any more, so nothing is cleared.
        assert!(!compositions.draw(A, 2, ""));
        assert_eq!(
            compositions.take(B).map(|composition| composition.shown),
            Some("さ".to_string())
        );
    }

    #[test]
    fn a_key_without_a_context_asks_for_one_and_then_waits() {
        let mut contexts = InputContexts::default();
        let t0 = Instant::now();
        hold(&mut contexts, press(A, S), t0);
        hold(&mut contexts, release(A, S), t0);
        assert_eq!(does(&mut contexts, t0), "create 0xa00001");
        assert_eq!(does(&mut contexts, at(t0, 200)), "wait 300");
        contexts.created(2);
        assert_eq!(
            does(&mut contexts, at(t0, 210)),
            "press 39 in 0xa00001 to 2"
        );
        assert_eq!(
            does(&mut contexts, at(t0, 210)),
            "release 39 in 0xa00001 to 2"
        );
        assert_eq!(does(&mut contexts, at(t0, 210)), "idle");
    }

    #[test]
    fn keys_that_waited_too_long_go_on_and_the_next_reply_ends_that() {
        let mut contexts = InputContexts::default();
        let t0 = Instant::now();
        hold(&mut contexts, press(A, S), t0);
        hold(&mut contexts, release(A, S), at(t0, 10));
        assert_eq!(does(&mut contexts, t0), "create 0xa00001");
        assert_eq!(
            does(&mut contexts, t0 + STUCK),
            "plain press 39 in 0xa00001, release 39 in 0xa00001"
        );
        // Until the input method answers, keys go on at once.
        hold(&mut contexts, press(A, S), at(t0, 600));
        assert_eq!(
            does(&mut contexts, at(t0, 600)),
            "plain press 39 in 0xa00001"
        );
        contexts.created(2);
        hold(&mut contexts, press(B, S), at(t0, 900));
        assert_eq!(does(&mut contexts, at(t0, 900)), "create 0xa0000a");
        assert_eq!(does(&mut contexts, at(t0, 900)), "wait 500");
    }

    #[test]
    fn a_window_waiting_for_a_context_does_not_hold_up_another() {
        let mut contexts = InputContexts::default();
        let t0 = Instant::now();
        with_context(&mut contexts, B, 2);
        hold(&mut contexts, press(A, S), t0);
        hold(&mut contexts, press(B, S), t0);
        assert_eq!(does(&mut contexts, t0), "press 39 in 0xa0000a to 2");
        assert_eq!(does(&mut contexts, t0), "create 0xa00001");
    }

    /// Codex's case: a click ends a composition, Delete is typed, another tab of
    /// the same window is clicked, and the input method answers only then.
    #[test]
    fn a_held_key_is_done_with_before_the_next_click() {
        let mut contexts = InputContexts::default();
        let t0 = Instant::now();
        with_context(&mut contexts, A, 2);
        contexts.retire(A, 2, None);
        hold(&mut contexts, press(A, DELETE), t0);
        contexts.order.hold(click(1), at(t0, 10));
        hold(&mut contexts, press(A, S), at(t0, 20));
        assert_eq!(does(&mut contexts, at(t0, 20)), "wait 480");
        contexts.reset_answered(2);
        assert_eq!(does(&mut contexts, at(t0, 30)), "create 0xa00001");
        contexts.created(3);
        assert_eq!(
            does(&mut contexts, at(t0, 40)),
            "press 119 in 0xa00001 to 3"
        );
        assert_eq!(does(&mut contexts, at(t0, 40)), "wait 500");
        contexts.order.returned(3, &press(A, DELETE), at(t0, 50));
        assert_eq!(does(&mut contexts, at(t0, 50)), "click 1");
        // What was typed after the click goes on after it.
        assert_eq!(does(&mut contexts, at(t0, 50)), "press 39 in 0xa00001 to 3");
    }

    #[test]
    fn a_held_key_goes_on_without_the_input_method_before_the_next_click() {
        let mut contexts = InputContexts::default();
        let t0 = Instant::now();
        with_context(&mut contexts, A, 2);
        contexts.retire(A, 2, None);
        hold(&mut contexts, press(A, DELETE), t0);
        contexts.order.hold(click(1), at(t0, 10));
        assert_eq!(
            does(&mut contexts, t0 + STUCK),
            "plain press 119 in 0xa00001"
        );
        assert_eq!(does(&mut contexts, t0 + STUCK), "click 1");
    }

    #[test]
    fn an_unanswered_key_is_handled_once_and_before_the_click() {
        let mut contexts = InputContexts::default();
        let t0 = Instant::now();
        with_context(&mut contexts, A, 2);
        hold(&mut contexts, press(A, DELETE), t0);
        assert_eq!(does(&mut contexts, t0), "press 119 in 0xa00001 to 2");
        contexts.order.hold(click(1), at(t0, 10));
        assert_eq!(does(&mut contexts, at(t0, 10)), "wait 490");
        assert_eq!(
            does(&mut contexts, t0 + STUCK),
            "plain press 119 in 0xa00001"
        );
        assert_eq!(does(&mut contexts, t0 + STUCK), "click 1");
        // Its context gives it back or composes it to nobody, and the window
        // has asked for another one.
        assert!(contexts.is_retired(2));
        assert_eq!(contexts.next_request(), Some(A));
        assert_eq!(contexts.created(3), Some(A));
        assert_eq!(contexts.input_context(A), Some(3));
    }

    #[test]
    fn an_unanswered_key_of_a_composition_is_left_to_it() {
        let mut contexts = InputContexts::default();
        let t0 = Instant::now();
        with_context(&mut contexts, A, 2);
        hold(&mut contexts, press(A, S), t0);
        assert_eq!(does(&mut contexts, t0), "press 39 in 0xa00001 to 2");
        contexts.order.hold(click(1), at(t0, 10));
        let next = contexts.step(t0 + STUCK, |ic| ic == 2);
        assert!(matches!(next, Step::Next(_)));
        assert_eq!(contexts.input_context(A), Some(2));
    }

    /// A file another process hands over, say: what the app does on its own
    /// waits for the keys typed before it, as a click does, and holds up those
    /// typed after it.
    #[test]
    fn a_call_waits_for_the_keys_before_it() {
        let mut contexts = InputContexts::default();
        let t0 = Instant::now();
        with_context(&mut contexts, A, 2);
        let called = std::rc::Rc::new(std::cell::Cell::new(false));
        hold(&mut contexts, press(A, DELETE), t0);
        let calls = called.clone();
        let call = Held::Call(Box::new(move || calls.set(true)));
        contexts.order.hold(call, at(t0, 10));
        hold(&mut contexts, press(A, S), at(t0, 20));
        assert_eq!(does(&mut contexts, t0), "press 119 in 0xa00001 to 2");
        assert_eq!(does(&mut contexts, at(t0, 20)), "wait 480");
        assert!(!called.get());
        contexts.order.returned(2, &press(A, DELETE), at(t0, 30));
        assert_eq!(does(&mut contexts, at(t0, 30)), "call");
        assert!(called.get());
        assert_eq!(does(&mut contexts, at(t0, 30)), "press 39 in 0xa00001 to 2");
    }

    #[test]
    fn a_call_goes_on_after_a_silent_input_method_and_the_keys_it_had() {
        let mut contexts = InputContexts::default();
        let t0 = Instant::now();
        with_context(&mut contexts, A, 2);
        hold(&mut contexts, press(A, DELETE), t0);
        contexts.order.hold(Held::Call(Box::new(|| ())), at(t0, 10));
        assert_eq!(does(&mut contexts, t0), "press 119 in 0xa00001 to 2");
        assert_eq!(
            does(&mut contexts, t0 + STUCK),
            "plain press 119 in 0xa00001"
        );
        assert_eq!(does(&mut contexts, t0 + STUCK), "call");
        assert!(contexts.is_retired(2));
    }
}
