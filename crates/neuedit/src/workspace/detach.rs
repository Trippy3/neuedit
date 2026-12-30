//! Moving a tab into a window of its own: by dragging it out of the window, or with
//! `MoveToNewWindow`. Dragging a tab onto another tab of the bar puts it there.
//!
//! A drag that leaves the window is not shown outside it, but the window still gets the
//! button's release, wherever it happens (X11 and macOS give the release to the window
//! the press was in), so a release outside the window is where the tab goes.
//!
//! The document is carried, not moved (`document_view::carry`): its view is made again in
//! the new window. At any moment only one of the two can be edited:
//!
//! 1. The new window opens without the document ([`Arriving`]), but with its page made.
//!    Until the window system gives it the keyboard, keys still go to the document here,
//!    as they do before any move.
//! 2. It is told so in the order of the input (`vendor/README.md`): the keys before that
//!    are done with, here, and those after it wait. There [`Workspace::receive`] takes the
//!    document's state and makes its view, and only then does the tab leave this window.
//! 3. The keys that waited go to the document there.
//!
//! Nothing else moves the tab. If the new window is not given the keyboard
//! ([`KEYBOARD_WAITS`]), the user is still typing here, and with the tab gone the rest
//! would go to the document next to it. Then, or if the document cannot be made there (its
//! page), or this window has come to ask something, the tab stays, edits and all, and the
//! new window goes. Until then neither window closes, takes files or moves another tab
//! (`CloseState::Moving`).

use std::time::Duration;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::*;

use super::close::CloseState;
use super::{Workspace, open, window_title};
use crate::actions::MoveToNewWindow;
use crate::document_view::{Carried, DocumentView, NewPage};
use crate::html::PageScroll;
use crate::input_order;

/// A new window moved out with the keyboard opens this far down and right of its window.
const CASCADE: Pixels = px(32.);
/// Where the pointer is on a new window dropped out of this one: over its first tab.
const GRAB: Point<Pixels> = point(px(80.), px(16.));
/// How long to wait for a page to say where it is scrolled to.
const PAGE_SCROLL_WAIT: Duration = Duration::from_millis(300);
/// How long the new window waits for the keyboard before the tab stays where it is: so many
/// times so long. In parts, for the app to read its events in between: after a stall, one
/// long wait could be over before the keyboard, given long ago, is noticed.
const KEYBOARD_WAITS: (usize, Duration) = (10, Duration::from_millis(100));

const ONLY_TAB: &str = "タブが 1 つだけなので、新しいウィンドウには移しません";
const SETTINGS_STAY: &str = "設定は新しいウィンドウに移せません";
const COMPOSING: &str = "変換中の文字を確定してから、もう一度タブを移してください";
const NOT_MOVED: &str = "タブを新しいウィンドウに移せませんでした。もう一度試してください";

/// A tab being dragged.
#[derive(Clone)]
pub(super) struct DraggedTab {
    tab: EntityId,
    /// `None` for the settings, which stay in their window.
    document: Option<Entity<DocumentView>>,
    label: SharedString,
}

impl DraggedTab {
    pub(super) fn new(
        tab: EntityId,
        document: Option<Entity<DocumentView>>,
        label: impl Into<SharedString>,
    ) -> Self {
        Self {
            tab,
            document,
            label: label.into(),
        }
    }

    /// What follows the pointer while the tab is dragged.
    pub(super) fn view(&self, cx: &mut App) -> Entity<DraggedTabView> {
        let label = self.label.clone();
        cx.new(|_| DraggedTabView { label })
    }
}

/// What follows the pointer while a tab is dragged, inside the window.
pub(super) struct DraggedTabView {
    label: SharedString,
}

impl Render for DraggedTabView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_3()
            .py_1()
            .border_1()
            .border_color(cx.theme().border)
            .rounded(cx.theme().radius)
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .opacity(0.85)
            .child(self.label.clone())
    }
}

impl Workspace {
    /// Note that `dragged` started, to know it when the button is released outside the
    /// window.
    pub(super) fn start_tab_drag(&mut self, dragged: &DraggedTab) {
        self.dragging = Some(dragged.clone());
    }

    /// A tab dropped on the tab at `index` takes its place. (A tab of another window is
    /// not taken: windows are not joined.)
    pub(super) fn drop_tab(&mut self, dragged: &DraggedTab, index: usize, cx: &mut Context<Self>) {
        if let Some(from) = self.position_of(dragged.tab) {
            self.tabs.move_item(from, index);
            cx.notify();
        }
    }

    /// The left button released outside the window: a tab of this window being dragged
    /// moves into a window of its own there. The settings stay, and a notice says so.
    pub(super) fn on_mouse_up_outside(
        &mut self,
        event: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(dragged) = self.dragging.take() else {
            return;
        };
        if !cx.has_active_drag() {
            return;
        }
        let Some(document) = dragged.document else {
            return self.notify_user(SETTINGS_STAY, cx);
        };
        let origin = window.bounds().origin + event.position - GRAB;
        self.detach(document, origin, window, cx);
    }

    pub(super) fn move_to_new_window(
        &mut self,
        _: &MoveToNewWindow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(document) = self.active_document().cloned() {
            let origin = window.bounds().origin + point(CASCADE, CASCADE);
            self.detach(document, origin, window, cx);
        }
    }

    /// Move `document` into a new window at `origin`, the size of this one. The
    /// window's only tab stays, and so does one in which text is being composed; the
    /// status line says so. Nothing happens while something is being closed or asked about.
    fn detach(
        &mut self,
        document: Entity<DocumentView>,
        origin: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let in_this_window = self.position_of(document.entity_id()).is_some();
        if !in_this_window || !self.accepts_files() || window.has_active_prompt() {
            return;
        }
        if self.tabs.len() < 2 {
            return self.notify_user(ONLY_TAB, cx);
        }
        if !document.read(cx).can_move(cx) {
            return self.notify_user(COMPOSING, cx);
        }
        self.close_state = CloseState::Moving;
        let bounds = Bounds::new(origin, window.bounds().size);
        let title = {
            let document = document.read(cx);
            window_title(
                Some(&document.name()),
                document.is_dirty(),
                document.disk_status(),
            )
        };
        let scroll = document.read(cx).page_scroll(cx);
        cx.spawn_in(window, async move |this, cx| {
            let limit = cx.background_executor().timer(PAGE_SCROLL_WAIT);
            let scroll = match futures::future::select(scroll, Box::pin(limit)).await {
                futures::future::Either::Left((Ok(scroll), _)) => scroll,
                _ => None,
            };
            let from = Source {
                document,
                window: cx.window_handle(),
                workspace: this.clone(),
            };
            let opening = cx.update(|_, cx| {
                open::open_window_with(bounds, title, cx, move |workspace, window, cx| {
                    workspace.expect_tab(from, scroll, window, cx);
                })
            });
            let opened = match opening {
                Ok(opening) => opening.await,
                Err(error) => Err(error),
            };
            match opened {
                Ok((window, workspace)) => {
                    let (times, wait) = KEYBOARD_WAITS;
                    for _ in 0..times {
                        cx.background_executor().timer(wait).await;
                    }
                    let mut cx = (**cx).clone();
                    let workspace = workspace.downgrade();
                    let given_up =
                        input_order::after_input(move || give_up(window, &workspace, &mut cx));
                    // An error means that the app is quitting.
                    let _ = given_up.await;
                }
                Err(error) => {
                    eprintln!("cannot open a window for the tab: {error:#}");
                    let _ = this.update(cx, |this, cx| {
                        this.close_state = CloseState::Idle;
                        this.notify_user(NOT_MOVED, cx);
                    });
                }
            }
        })
        .detach();
    }

    /// This new window is for the tab `from`: make its page here, and receive the tab
    /// when this window gets the keyboard.
    fn expect_tab(
        &mut self,
        from: Source,
        scroll: Option<PageScroll>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_state = CloseState::Moving;
        let page = NewPage::make(from.document.read(cx).page_source(), window, cx);
        let keyboard = cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                this.receive(window, cx);
            }
        });
        self.arriving = Some(Arriving {
            from,
            scroll,
            page,
            _keyboard: keyboard,
        });
    }

    /// Take the tab this window was opened for out of its window, as it is now; nothing
    /// happens if it is here already. If it cannot be made here it stays there, and this
    /// window goes.
    fn receive(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Arriving {
            from, scroll, page, ..
        }) = self.arriving.take()
        else {
            return;
        };
        let received = page.map_err(NotMoved::PageFailed).and_then(|page| {
            let mut carried = from.carry(scroll, cx)?;
            carried
                .take_page(page, window, cx)
                .map_err(NotMoved::PageFailed)?;
            Ok(carried)
        });
        match received {
            Ok(carried) => {
                let document = cx.new(|cx| DocumentView::adopt(carried, window, cx));
                self.insert(document, window, cx);
                self.close_state = CloseState::Idle;
                from.tab_left(cx);
            }
            Err(reason) => {
                from.tab_stays(reason, cx);
                window.remove_window();
            }
        }
    }
}

/// The tab a new window was opened for, which is still in its old window.
pub(super) struct Arriving {
    from: Source,
    scroll: Option<PageScroll>,
    /// The tab's page, made in the new window, or why it could not be.
    page: anyhow::Result<Option<NewPage>>,
    _keyboard: Subscription,
}

/// Why a tab stays in its window.
enum NotMoved {
    /// The window has gone, or is asking about something, or text is being composed there.
    NotNow,
    /// The new window was not given the keyboard.
    NoKeyboard,
    /// Its page could not be made in the new window.
    PageFailed(anyhow::Error),
}

/// A tab that is moving, in the window it is in.
struct Source {
    document: Entity<DocumentView>,
    window: AnyWindowHandle,
    workspace: WeakEntity<Workspace>,
}

impl Source {
    /// The document's state now, if it may still move.
    fn carry(&self, scroll: Option<PageScroll>, cx: &App) -> Result<Carried, NotMoved> {
        let workspace = self.workspace.upgrade().ok_or(NotMoved::NotNow)?;
        let workspace = workspace.read(cx);
        let is_here = workspace.position_of(self.document.entity_id());
        if is_here.is_none() || workspace.prompts > 0 {
            return Err(NotMoved::NotNow);
        }
        let document = self.document.read(cx);
        document.carry(scroll, cx).ok_or(NotMoved::NotNow)
    }

    /// The document is in its new window: its tab leaves this one.
    fn tab_left(&self, cx: &mut App) {
        self.update(cx, |workspace, window, cx| {
            workspace.remove_tab(self.document.entity_id(), window, cx);
        });
    }

    /// The document stays here, for `reason`.
    fn tab_stays(&self, reason: NotMoved, cx: &mut App) {
        self.update(cx, |workspace, window, cx| match reason {
            NotMoved::NotNow => workspace.notify_user(NOT_MOVED, cx),
            // Not a prompt: it would take the keys the user is typing.
            NotMoved::NoKeyboard => {
                eprintln!("the tab stays: its new window was not given the keyboard");
                workspace.notify_user(NOT_MOVED, cx);
            }
            NotMoved::PageFailed(error) => self.document.update(cx, |document, cx| {
                document.report_not_moved(&format!("{error:#}"), window, cx)
            }),
        });
    }

    /// The move is over: `end` it in this window, which may be closed again.
    fn update(
        &self,
        cx: &mut App,
        end: impl FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>),
    ) {
        let ended = self.window.update(cx, |_, window, cx| {
            self.workspace.update(cx, |workspace, cx| {
                workspace.close_state = CloseState::Idle;
                end(workspace, window, cx);
            })
        });
        if let Err(error) = ended.flatten() {
            eprintln!("the window of the moved tab is gone: {error:#}");
        }
    }
}

/// The new window `window` was not given the keyboard: its tab stays where it is, and this
/// window goes. For an action in the order of the input: the keyboard may have come before
/// it. Nothing happens if the tab is here already.
fn give_up(window: AnyWindowHandle, workspace: &WeakEntity<Workspace>, cx: &mut AsyncApp) {
    // An error means that the window is gone: it could not receive the tab.
    let _ = window.update(cx, |_, window, cx| {
        let arriving = workspace.update(cx, |workspace, _| workspace.arriving.take());
        if let Ok(Some(Arriving { from, page, .. })) = arriving {
            drop(page);
            from.tab_stays(NotMoved::NoKeyboard, cx);
            window.remove_window();
        }
    });
}
