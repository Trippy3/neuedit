//! The folder pane's place in the window: at the left of the document, hidden until asked
//! for, as wide as the user makes it.

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::resizable::{HandleEdge, resize_handle};
use gpui_kit::*;

use super::folder_pane::{FolderPane, PaneEvent};
use super::{TabContent, Workspace};
use crate::actions::ToggleFolders;
use crate::opener;

const FIRST_WIDTH: Pixels = px(250.);
const LEAST_WIDTH: Pixels = px(150.);
/// What the document keeps when the pane is made wider or the window narrower.
const LEAST_DOCUMENT: Pixels = px(300.);

pub(super) struct Pane {
    /// Made when the pane is first shown.
    folders: Option<(Entity<FolderPane>, Subscription)>,
    shown: bool,
    width: Pixels,
}

impl Default for Pane {
    fn default() -> Self {
        Self {
            folders: None,
            shown: false,
            width: FIRST_WIDTH,
        }
    }
}

impl Pane {
    /// How much of a window `window_width` wide the pane takes.
    fn width_in(&self, window_width: Pixels) -> Pixels {
        if !self.shown {
            return px(0.);
        }
        let most = (window_width - LEAST_DOCUMENT).max(LEAST_WIDTH);
        self.width.clamp(LEAST_WIDTH, most)
    }
}

/// The pane's edge being dragged.
#[derive(Clone)]
struct PaneEdge;

impl Render for PaneEdge {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

impl Workspace {
    /// Not beside the settings; it is back with the next document.
    pub(super) fn folders_shown(&self) -> bool {
        self.pane.shown && !self.shows_settings()
    }

    pub(super) fn toggle_folders(
        &mut self,
        _: &ToggleFolders,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pane.shown = !self.pane.shown;
        let shown = self.pane.shown;
        if self.pane.folders.is_none() {
            let folders = cx.new(FolderPane::new);
            let events = cx.subscribe_in(&folders, window, Self::on_pane_event);
            self.pane.folders = Some((folders, events));
        }
        self.tell_pane(cx);
        if let Some((folders, _)) = &self.pane.folders {
            let had_keyboard = folders.focus_handle(cx).contains_focused(window, cx);
            folders.update(cx, |folders, cx| folders.set_shown(shown, cx));
            if !shown && had_keyboard {
                self.focus_shown(window, cx);
            }
        }
        cx.notify();
    }

    /// Tell the pane which document is selected.
    pub(super) fn tell_pane(&self, cx: &mut Context<Self>) {
        let Some((folders, _)) = &self.pane.folders else {
            return;
        };
        let shown = self.folders_shown();
        let path = self
            .active_document()
            .and_then(|document| Some(document.read(cx).path()?.to_path_buf()));
        folders.update(cx, |folders, cx| {
            folders.set_current(path.as_deref(), cx);
            if folders.is_shown() != shown {
                folders.set_shown(shown, cx);
            }
        });
    }

    fn on_pane_event(
        &mut self,
        folders: &Entity<FolderPane>,
        event: &PaneEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            PaneEvent::Open(path) => {
                // Selecting it would do nothing if it is selected.
                let is_selected = (self.active_document())
                    .is_some_and(|document| document.read(cx).path() == Some(path));
                if is_selected {
                    self.focus_shown(window, cx);
                } else if self.accepts_files() {
                    opener::open_into(window.window_handle(), vec![path.clone()], cx);
                }
            }
            PaneEvent::ChooseFolder => {
                let folders = folders.clone();
                self.choose(true, window, cx, move |_, mut chosen, _, cx| {
                    if let Some(folder) = chosen.pop() {
                        folders.update(cx, |folders, cx| folders.set_root(folder, cx));
                    }
                });
            }
            PaneEvent::Leave => self.focus_shown(window, cx),
        }
    }

    /// Give the keyboard to what the selected tab shows, or to the view without a tab.
    pub(super) fn focus_shown(&self, window: &mut Window, cx: &mut Context<Self>) {
        match self.tabs.active_item().map(|tab| &tab.content) {
            Some(TabContent::Document(document)) => {
                document.update(cx, |document, cx| document.focus(window, cx));
            }
            Some(TabContent::Settings { view, .. }) => view.focus_handle(cx).focus(window, cx),
            None => self.focus_handle.focus(window, cx),
        }
    }

    /// The pane, if it is shown. Tells the document how wide it is going to be.
    pub(super) fn pane(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let window_width = window.viewport_size().width;
        let width = self.pane.width_in(window_width);
        if let Some(document) = self.active_document() {
            document.update(cx, |document, _| document.set_width(window_width - width));
        }
        let (folders, _) = (self.pane.folders.as_ref()).filter(|_| self.folders_shown())?;
        let edge = resize_handle("pane-edge", Axis::Horizontal)
            .inside(HandleEdge::Trailing)
            .on_drag(PaneEdge, |edge: &PaneEdge, _, _, cx| {
                cx.stop_propagation();
                cx.new(|_| edge.clone())
            });
        let pane = div()
            .relative()
            .flex_none()
            .w(width)
            .h_full()
            .bg(cx.theme().tab_bar)
            .child(folders.clone())
            .child(edge)
            .on_drag_move(
                cx.listener(move |this, event: &DragMoveEvent<PaneEdge>, _, cx| {
                    this.pane.width = event.event.position.x;
                    this.pane.width = this.pane.width_in(window_width);
                    cx.notify();
                }),
            );
        Some(pane.into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::px;

    use super::{FIRST_WIDTH, LEAST_WIDTH, Pane};

    #[test]
    fn the_document_keeps_its_room() {
        let mut pane = Pane::default();
        assert_eq!(pane.width_in(px(1100.)), px(0.));
        pane.shown = true;
        assert_eq!(pane.width_in(px(1100.)), FIRST_WIDTH);
        pane.width = px(2000.);
        assert_eq!(pane.width_in(px(1100.)), px(800.));
        pane.width = px(10.);
        assert_eq!(pane.width_in(px(1100.)), LEAST_WIDTH);
        // Too narrow for both.
        assert_eq!(pane.width_in(px(300.)), LEAST_WIDTH);
    }
}
