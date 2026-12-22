//! Moving a tab into a window of its own: by dragging it out of the window, or with
//! `MoveToNewWindow`. Dragging a tab onto another tab of the bar puts it there.
//!
//! A drag that leaves the window is not shown outside it, but the window still gets the
//! button's release, wherever it happens (X11 and macOS give the release to the window
//! the press was in), so a release outside the window is where the tab goes.
//!
//! The document is carried, not moved (`document_view::carry`): the new window makes
//! its view again from the state taken as it is built, and only once it is open does
//! the tab leave this window; if any part of it cannot be made there (its page), it
//! stays, edits and all, and the user is told. Until then this window does not close, take files or
//! move another tab (`CloseState::Moving`).

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::*;

use super::close::CloseState;
use super::{Workspace, open, window_title};
use crate::actions::MoveToNewWindow;
use crate::document_view::DocumentView;
use crate::html::PageScroll;
use crate::input_order;

/// A new window moved out with the keyboard opens this far down and right of its window.
const CASCADE: Pixels = px(32.);
/// Where the pointer is on a new window dropped out of this one: over its first tab.
const GRAB: Point<Pixels> = point(px(80.), px(16.));
/// How long to wait for a page to say where it is scrolled to.
const PAGE_SCROLL_WAIT: Duration = Duration::from_millis(300);

/// A tab being dragged.
#[derive(Clone)]
pub(super) struct DraggedTab {
    document: Entity<DocumentView>,
    label: SharedString,
}

impl DraggedTab {
    pub(super) fn new(document: Entity<DocumentView>, label: impl Into<SharedString>) -> Self {
        Self {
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
        self.dragging = Some(dragged.document.clone());
    }

    /// A tab dropped on the tab at `index` takes its place. (A tab of another window is
    /// not taken: windows are not joined.)
    pub(super) fn drop_tab(&mut self, dragged: &DraggedTab, index: usize, cx: &mut Context<Self>) {
        if let Some(from) = self.tabs.position(|tab| tab.document == dragged.document) {
            self.tabs.move_item(from, index);
            cx.notify();
        }
    }

    /// The left button released outside the window: a tab of this window being dragged
    /// moves into a window of its own there.
    pub(super) fn on_mouse_up_outside(
        &mut self,
        event: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(document) = self.dragging.take() else {
            return;
        };
        if !cx.has_active_drag() {
            return;
        }
        let origin = window.bounds().origin + event.position - GRAB;
        self.detach(document, origin, window, cx);
    }

    pub(super) fn move_to_new_window(
        &mut self,
        _: &MoveToNewWindow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(tab) = self.tabs.active_item() {
            let document = tab.document.clone();
            let origin = window.bounds().origin + point(CASCADE, CASCADE);
            self.detach(document, origin, window, cx);
        }
    }

    /// Move `document` into a new window at `origin`, the size of this one. Nothing
    /// happens for the window's only tab, while something is being closed or asked
    /// about, or while text is being composed.
    fn detach(
        &mut self,
        document: Entity<DocumentView>,
        origin: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let in_this_window = self.tabs.position(|tab| tab.document == document).is_some();
        if self.tabs.len() < 2
            || !in_this_window
            || !self.accepts_files()
            || window.has_active_prompt()
            || !document.read(cx).can_move(cx)
        {
            return;
        }
        self.close_state = CloseState::Moving;
        let bounds = Bounds::new(origin, window.bounds().size);
        let scroll = document.read(cx).page_scroll(cx);
        cx.spawn_in(window, async move |this, cx| {
            let limit = cx.background_executor().timer(PAGE_SCROLL_WAIT);
            let scroll = match futures::future::select(scroll, Box::pin(limit)).await {
                futures::future::Either::Left((Ok(scroll), _)) => scroll,
                _ => None,
            };
            let built = Rc::new(RefCell::new(Built::NotCarried));
            // Keys typed meanwhile, and still with the input method, belong to the document:
            // it is carried with them, rather than leaving them to the tab shown next.
            let opening = {
                let (document, built, mut cx) = (document.clone(), built.clone(), cx.clone());
                input_order::after_input(move || {
                    cx.update(|_, cx| open_carried(document, scroll, bounds, built, cx))
                })
                .await
            };
            let opened = match opening.flatten() {
                Ok(opening) => opening.await,
                Err(error) => Err(error),
            };
            let built = built.replace(Built::NotCarried);
            match (&opened, &built) {
                (Ok(_), Built::Moved) => {}
                (Ok((handle, _)), _) => {
                    // Nothing was moved into it.
                    let _ = handle.update(cx, |_, window, _| window.remove_window());
                }
                (Err(error), _) => eprintln!("cannot open a window for the tab: {error:#}"),
            }
            let moved = opened.is_ok() && matches!(built, Built::Moved);
            let _ = this.update_in(cx, |this, window, cx| {
                this.close_state = CloseState::Idle;
                if moved {
                    this.remove_document(&document, window, cx);
                } else if let Built::PageFailed(reason) = &built {
                    document.update(cx, |document, cx| {
                        document.report_not_moved(reason, window, cx)
                    });
                }
            });
        })
        .detach();
    }
}

/// What building the new window made of the document.
enum Built {
    /// It moved: the new window holds it.
    Moved,
    /// It could not be carried as the window was built (text came to be composed).
    NotCarried,
    /// Its page could not be made in the new window, for this reason.
    PageFailed(String),
}

/// Open a window at `bounds` holding `document`, carried from its window as the new
/// window is built; `built` tells what came of it. Only a document whose every part
/// was made again there is put in it.
fn open_carried(
    document: Entity<DocumentView>,
    scroll: Option<PageScroll>,
    bounds: Bounds<Pixels>,
    built: Rc<RefCell<Built>>,
    cx: &mut App,
) -> Task<anyhow::Result<(AnyWindowHandle, Entity<Workspace>)>> {
    let title = {
        let document = document.read(cx);
        window_title(
            Some(document.path()),
            document.is_dirty(),
            document.disk_status(),
        )
    };
    open::open_window_with(bounds, title, cx, move |workspace, window, cx| {
        let Some(mut carried) = document.read(cx).carry(scroll, cx) else {
            return;
        };
        if let Err(error) = carried.make_page(window, cx) {
            *built.borrow_mut() = Built::PageFailed(format!("{error:#}"));
            return;
        }
        let adopted = cx.new(|cx| DocumentView::adopt(carried, window, cx));
        workspace.insert(adopted, window, cx);
        *built.borrow_mut() = Built::Moved;
    })
}
