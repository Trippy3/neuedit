//! A window and its tabs.

#[cfg(not(target_os = "macos"))]
mod app_menu;
mod blank;
mod choose;
mod close;
mod controls;
mod detach;
mod folder_pane;
mod menus;
mod notice;
mod open;
mod pane;
mod quit;
mod status;

pub use controls::tip;

use std::path::{Path, PathBuf};

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use ne_core::tabs::Tabs;

pub use choose::choose_without_window;
pub use open::{open_blank, open_paths};
pub use quit::{Dropped, close_all, confirm_quit};

use crate::actions::{NextTab, PreviousTab, Save, ToggleMode, ToggleTheme};
use crate::document_view::{
    DiskStatus, DocumentEvent, DocumentView, TAB_DOT, file_name, name_label, tab_dot,
};
use crate::theme;
use close::CloseState;
use detach::DraggedTab;

/// After `gpui_kit::init`.
pub fn init(cx: &mut App) {
    #[cfg(not(target_os = "macos"))]
    app_menu::init(cx);
    #[cfg(target_os = "macos")]
    let _ = cx;
}

/// "• name（外部で変更）— Neu Edit": the dot for unsaved edits, the word for a file
/// another program changed or deleted.
fn window_title(path: Option<&Path>, dirty: bool, disk: &DiskStatus) -> String {
    let Some(path) = path else {
        return "Neu Edit".into();
    };
    let dot = if dirty { "• " } else { "" };
    let word = disk
        .title_word()
        .map(|word| format!("（{word}）"))
        .unwrap_or_default();
    format!("{dot}{}{word} — Neu Edit", file_name(path))
}

struct TabEntry {
    document: Entity<DocumentView>,
    _subscription: Subscription,
    /// Redraws the tab bar and status line as the document changes.
    _observation: Subscription,
}

pub struct Workspace {
    tabs: Tabs<TabEntry>,
    close_state: CloseState,
    /// The window was opened without a file, and has none yet. Not so one that waits for a
    /// tab (`arriving`), which has no tab either: that one takes no files.
    blank: bool,
    /// The keyboard's place while there is no document.
    focus_handle: FocusHandle,
    /// The system's dialog to choose files is open for this window.
    choosing: bool,
    /// Prompts open in this window. While any is, the selected WebView stays hidden.
    prompts: usize,
    /// The document whose tab is being dragged (`detach`). Cleared by any release inside
    /// the window, so it never outlives its drag.
    dragging: Option<Entity<DocumentView>>,
    /// The tab this window was opened for, until it is here (`detach`).
    arriving: Option<detach::Arriving>,
    /// How far the tab bar is scrolled, when the tabs are wider than the window.
    tab_scroll: ScrollHandle,
    pane: pane::Pane,
    /// What is told for a moment under the tabs.
    notice: Option<notice::Notice>,
    #[cfg(not(target_os = "macos"))]
    app_menu: app_menu::AppMenu,
}

impl Workspace {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        open::register(window, cx);
        close::watch_close_button(window, cx);
        #[cfg(target_os = "macos")]
        menus::watch(window, cx);
        cx.observe_window_bounds(window, |this, _, _| this.reveal_tab())
            .detach();
        Self {
            tabs: Tabs::default(),
            close_state: CloseState::Idle,
            blank: false,
            focus_handle: cx.focus_handle(),
            choosing: false,
            prompts: 0,
            dragging: None,
            arriving: None,
            tab_scroll: ScrollHandle::new(),
            notice: None,
            pane: pane::Pane::default(),
            #[cfg(not(target_os = "macos"))]
            app_menu: Default::default(),
        }
    }

    fn add(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let document = cx.new(|cx| DocumentView::new(path, window, cx));
        self.insert(document, window, cx);
    }

    /// Add `document` as the last tab, and select it.
    fn insert(
        &mut self,
        document: Entity<DocumentView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let entry = Self::entry(document, window, cx);
        self.blank = false;
        self.show_active(false, window, cx);
        self.tabs.push(entry);
        self.show_active(true, window, cx);
        self.update_title(window, cx);
        cx.notify();
    }

    fn entry(
        document: Entity<DocumentView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> TabEntry {
        TabEntry {
            _subscription: cx.subscribe_in(&document, window, Self::on_document_event),
            _observation: cx.observe(&document, |_, _, cx| cx.notify()),
            document,
        }
    }

    /// Read the file of the tab at `index` again, if it could not be opened before.
    fn try_again(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let failed = self.tabs.get(index).and_then(|tab| {
            let document = tab.document.read(cx);
            document.failure().map(|_| document.path().to_path_buf())
        });
        let Some(path) = failed else {
            return;
        };
        let document = cx.new(|cx| DocumentView::new(path, window, cx));
        let entry = Self::entry(document, window, cx);
        self.tabs.replace(index, entry);
        if self.tabs.active() == Some(index) {
            self.show_active(true, window, cx);
        }
        self.update_title(window, cx);
        cx.notify();
    }

    fn on_document_event(
        &mut self,
        document: &Entity<DocumentView>,
        event: &DocumentEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            DocumentEvent::Changed => self.update_title(window, cx),
            DocumentEvent::Prompt(open) => self.prompt_shown(*open, cx),
            DocumentEvent::Show => self.show_document(document, window, cx),
        }
        cx.notify();
    }

    /// Count the prompts open in the window; while any is, the selected document is
    /// covered (its WebView, drawn above GPUI, is hidden so the prompt shows).
    fn prompt_shown(&mut self, open: bool, cx: &mut Context<Self>) {
        self.prompts = if open {
            self.prompts + 1
        } else {
            self.prompts.saturating_sub(1)
        };
        let covered = self.prompts > 0;
        if let Some(tab) = self.tabs.active_item() {
            tab.document
                .update(cx, |document, cx| document.set_covered(covered, cx));
        }
    }

    /// Show or hide the selected tab's document (its WebView, its keyboard focus).
    fn show_active(&self, shown: bool, window: &mut Window, cx: &mut Context<Self>) {
        let covered = self.prompts > 0;
        if shown {
            self.reveal_tab();
        }
        if let Some(tab) = self.tabs.active_item() {
            tab.document.update(cx, |document, cx| {
                document.set_covered(covered, cx);
                document.set_active(shown, window, cx);
            });
        }
    }

    /// Scroll the tab bar to the selected tab: opened last, selected with a key, or in a
    /// window made narrower, it may be past the end of the bar.
    fn reveal_tab(&self) {
        if let Some(index) = self.tabs.active() {
            self.tab_scroll.scroll_to_item(index);
        }
    }

    fn select(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.tabs.active() == Some(index) {
            return;
        }
        self.show_active(false, window, cx);
        self.tabs.select(index);
        self.show_active(true, window, cx);
        self.update_title(window, cx);
        cx.notify();
    }

    fn cycle(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.show_active(false, window, cx);
        self.tabs.cycle(forward);
        self.show_active(true, window, cx);
        self.update_title(window, cx);
        cx.notify();
    }

    fn update_title(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.tell_pane(cx);
        let title = match self.tabs.active_item() {
            Some(tab) => {
                let document = tab.document.read(cx);
                window_title(
                    Some(document.path()),
                    document.is_dirty(),
                    document.disk_status(),
                )
            }
            None => window_title(None, false, &DiskStatus::InSync),
        };
        window.set_window_title(&title);
    }

    fn next_tab(&mut self, _: &NextTab, window: &mut Window, cx: &mut Context<Self>) {
        self.cycle(true, window, cx);
    }

    fn previous_tab(&mut self, _: &PreviousTab, window: &mut Window, cx: &mut Context<Self>) {
        self.cycle(false, window, cx);
    }

    fn with_document(
        &self,
        cx: &mut Context<Self>,
        act: impl FnOnce(&mut DocumentView, &mut Context<DocumentView>),
    ) {
        if let Some(tab) = self.tabs.active_item() {
            tab.document.update(cx, act);
        }
    }

    fn tab_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity().downgrade();
        // Tabs of files that share a name say which folder each is in.
        let paths: Vec<PathBuf> = self
            .tabs
            .iter()
            .map(|tab| tab.document.read(cx).path().to_path_buf())
            .collect();
        let paths: Vec<&Path> = paths.iter().map(PathBuf::as_path).collect();
        let mut hints = ne_core::tabs::folder_hints(&paths).into_iter();
        let tabs = self.tabs.iter().enumerate().map(|(index, tab)| {
            let document = tab.document.read(cx);
            let label = file_name(document.path());
            let hint = hints.next().flatten();
            let dirty = document.is_dirty();
            let close = {
                let this = this.clone();
                let document = tab.document.clone();
                Button::new(("close-tab", index))
                    .ghost()
                    .xsmall()
                    .label("×")
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        let document = document.clone();
                        let _ =
                            this.update(cx, |this, cx| this.close_document(document, window, cx));
                    })
            };
            let dragged = DraggedTab::new(tab.document.clone(), label.clone());
            let (start, drop, middle) = (this.clone(), this.clone(), this.clone());
            let middle_document = tab.document.clone();
            // The tab's prefix sits outside the tab, so the mark goes with the close button.
            let aria_label = match &hint {
                Some(hint) => format!("{label} — {hint}"),
                None => label.clone(),
            };
            Tab::new()
                .aria_label(aria_label)
                .on_drag(dragged, move |dragged, _, _, cx| {
                    let _ = start.update(cx, |this, _| this.start_tab_drag(dragged));
                    dragged.view(cx)
                })
                .drag_over::<DraggedTab>(|style, _, _, cx| style.bg(cx.theme().drop_target))
                .on_drop(move |dragged: &DraggedTab, _, cx| {
                    let _ = drop.update(cx, |this, cx| this.drop_tab(dragged, index, cx));
                })
                // A middle click closes the tab, as its × does (asking about unsaved edits).
                .on_mouse_up(MouseButton::Middle, move |_, window, cx| {
                    cx.stop_propagation();
                    let document = middle_document.clone();
                    let _ = middle.update(cx, |this, cx| this.close_document(document, window, cx));
                })
                .child(name_label(
                    ("tab-name", index),
                    label,
                    document.shown_path(),
                    document.disk_status(),
                    document.disk_note(),
                    cx,
                ))
                .children(hint.map(|hint| {
                    div()
                        .flex_none()
                        .ml_1p5()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(hint)
                }))
                .suffix(
                    h_flex()
                        .gap_1()
                        .items_center()
                        // Its room is kept, or the tabs would shift at the first edit.
                        .child(
                            div()
                                .size(TAB_DOT)
                                .children(tab_dot(dirty, document.disk_status())),
                        )
                        .child(close),
                )
        });
        TabBar::new("tabs")
            .selected_index(self.tabs.active().unwrap_or_default())
            .track_scroll(&self.tab_scroll)
            .children(tabs)
            .prefix(self.leading_controls(cx))
            .suffix(self.controls(cx))
            .on_click(move |index, window, cx| {
                let _ = this.update(cx, |this, cx| this.select(*index, window, cx));
            })
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let active = self.tabs.active_item().map(|tab| tab.document.clone());
        // An HTML page is a window of its own, above all that is drawn here: the notice
        // takes room from it. Elsewhere it floats, so that the text does not move.
        let over_page = active
            .as_ref()
            .is_some_and(|document| document.read(cx).shows_page());
        let (above, floating) = match self.notice_card(cx) {
            Some(card) if over_page => (Some(card.flex_none().py_2()), None),
            card => (None, card.map(|card| card.absolute().top_3().left_0())),
        };
        let pane = self.pane(window, cx);
        let blank = self.blank.then(|| self.blank_view(cx));
        #[cfg(target_os = "macos")]
        let switches_mode = self.switches_mode(cx);
        // Elsewhere nothing shows that the key does nothing here.
        #[cfg(not(target_os = "macos"))]
        let switches_mode = active.is_some();
        v_flex()
            .id("workspace")
            .on_action(cx.listener(Self::choose_files))
            .on_action(cx.listener(Self::toggle_folders))
            // From the folder pane, or without a file; the document has its own.
            // The menu bar of macOS offers what is handled here, and greys out the rest.
            .when(switches_mode, |this| {
                this.on_action(cx.listener(|this, action: &ToggleMode, window, cx| {
                    this.with_document(cx, |document, cx| document.toggle_mode(action, window, cx))
                }))
            })
            .when(active.is_some(), |this| {
                this.on_action(cx.listener(|this, action: &Save, window, cx| {
                    this.with_document(cx, |document, cx| document.save(action, window, cx))
                }))
                // Says so if it is the only tab.
                .on_action(cx.listener(Self::move_to_new_window))
            })
            .on_action(|_: &ToggleTheme, window, cx| theme::toggle(window, cx))
            .on_action(cx.listener(Self::close_tab))
            .when(self.tabs.len() > 1, |this| {
                this.on_action(cx.listener(Self::next_tab))
                    .on_action(cx.listener(Self::previous_tab))
            })
            .map(|this| {
                #[cfg(target_os = "macos")]
                let this = crate::macos::window_actions(this);
                #[cfg(not(target_os = "macos"))]
                let this = Self::menu_actions(this, cx);
                this
            })
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up_outside))
            // Released inside, a tab's drag is over: dropped on a tab or nowhere.
            .capture_any_mouse_up(cx.listener(|this, _, _, _| this.dragging = None))
            .size_full()
            .bg(cx.theme().background)
            .child(self.tab_bar(cx))
            .child(
                h_flex()
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .items_stretch()
                    .children(pane)
                    .child(
                        v_flex().flex_1().min_w_0().h_full().children(above).child(
                            div()
                                .relative()
                                .w_full()
                                .flex_1()
                                .min_h_0()
                                .children(active)
                                .children(blank)
                                .children(floating),
                        ),
                    ),
            )
            .child(self.status_bar(cx))
    }
}
