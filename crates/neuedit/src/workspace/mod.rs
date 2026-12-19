//! A window and its tabs.

mod close;
mod detach;
mod open;

use std::path::{Path, PathBuf};

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use ne_core::tabs::Tabs;

pub use open::open_paths;

use crate::actions::{NextTab, PreviousTab};
use crate::document_view::{
    DiskStatus, DocumentEvent, DocumentView, file_name, name_label, unsaved_dot,
};
use close::CloseState;
use detach::DraggedTab;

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
}

pub struct Workspace {
    tabs: Tabs<TabEntry>,
    close_state: CloseState,
    /// Prompts open in this window. While any is, the selected WebView stays hidden.
    prompts: usize,
    /// The document whose tab is being dragged (`detach`). Cleared by any release inside
    /// the window, so it never outlives its drag.
    dragging: Option<Entity<DocumentView>>,
}

impl Workspace {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        open::register(window, cx);
        close::watch_close_button(window, cx);
        Self {
            tabs: Tabs::default(),
            close_state: CloseState::Idle,
            prompts: 0,
            dragging: None,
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
        let subscription = cx.subscribe_in(&document, window, Self::on_document_event);
        self.show_active(false, window, cx);
        self.tabs.push(TabEntry {
            document: document.clone(),
            _subscription: subscription,
        });
        // The tab bar appears at two tabs; then every document must know.
        match self.tabs.len() {
            2 => self.set_in_tabs(true, cx),
            n if n > 2 => document.update(cx, |document, cx| document.set_in_tabs(true, cx)),
            _ => {}
        }
        self.show_active(true, window, cx);
        self.update_title(window, cx);
        cx.notify();
    }

    fn on_document_event(
        &mut self,
        _: &Entity<DocumentView>,
        event: &DocumentEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            DocumentEvent::Changed => self.update_title(window, cx),
            DocumentEvent::Prompt(open) => {
                self.prompts = if *open {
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
        }
        cx.notify();
    }

    fn set_in_tabs(&self, in_tabs: bool, cx: &mut Context<Self>) {
        for tab in self.tabs.iter() {
            tab.document
                .update(cx, |document, cx| document.set_in_tabs(in_tabs, cx));
        }
    }

    /// Show or hide the selected tab's document (its WebView, its keyboard focus).
    fn show_active(&self, shown: bool, window: &mut Window, cx: &mut Context<Self>) {
        let covered = self.prompts > 0;
        if let Some(tab) = self.tabs.active_item() {
            tab.document.update(cx, |document, cx| {
                document.set_covered(covered, cx);
                document.set_active(shown, window, cx);
            });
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

    fn update_title(&self, window: &mut Window, cx: &App) {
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

    fn tab_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity().downgrade();
        let tabs = self.tabs.iter().enumerate().map(|(index, tab)| {
            let document = tab.document.read(cx);
            let label = file_name(document.path());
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
            let (start, drop) = (this.clone(), this.clone());
            // The tab's prefix sits outside the tab, so the mark goes with the close button.
            Tab::new()
                .aria_label(label.clone())
                .on_drag(dragged, move |dragged, _, _, cx| {
                    let _ = start.update(cx, |this, _| this.start_tab_drag(dragged));
                    dragged.view(cx)
                })
                .drag_over::<DraggedTab>(|style, _, _, cx| style.bg(cx.theme().drop_target))
                .on_drop(move |dragged: &DraggedTab, _, cx| {
                    let _ = drop.update(cx, |this, cx| this.drop_tab(dragged, index, cx));
                })
                .child(name_label(
                    ("tab-name", index),
                    label,
                    document.disk_status(),
                    cx,
                ))
                .suffix(
                    h_flex()
                        .gap_1()
                        .items_center()
                        .when(dirty, |this| this.child(unsaved_dot(cx)))
                        .child(close),
                )
        });
        TabBar::new("tabs")
            .selected_index(self.tabs.active().unwrap_or_default())
            .children(tabs)
            .on_click(move |index, window, cx| {
                let _ = this.update(cx, |this, cx| this.select(*index, window, cx));
            })
    }
}

impl Render for Workspace {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let active = self.tabs.active_item().map(|tab| tab.document.clone());
        v_flex()
            .id("workspace")
            .on_action(cx.listener(Self::close_tab))
            .on_action(cx.listener(Self::next_tab))
            .on_action(cx.listener(Self::previous_tab))
            .on_action(cx.listener(Self::move_to_new_window))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up_outside))
            // Released inside, a tab's drag is over: dropped on a tab or nowhere.
            .capture_any_mouse_up(cx.listener(|this, _, _, _| this.dragging = None))
            .size_full()
            .bg(cx.theme().background)
            .when(self.tabs.len() > 1, |this| this.child(self.tab_bar(cx)))
            .child(div().flex_1().min_h_0().children(active))
    }
}
