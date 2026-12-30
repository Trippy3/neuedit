//! Closing tabs and the window, one close at a time.

use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui_kit::*;
use gpui_webview::WebView;

use super::quit::Dropped;
use super::{TabContent, Workspace};
use crate::actions::CloseTab;
use crate::document_view::{Closing, DocumentView, LOST_UNLESS_SAVED};
use crate::input_order;

/// Where the window is in closing something. The window's close button, Ctrl+W and a
/// tab's × share it, so a second request while one is being answered or carried out is
/// ignored rather than stacking prompts (GPUI keeps one prompt per window, and a newer
/// one replaces the older, whose answer then never comes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CloseState {
    Idle,
    /// Asking about unsaved edits before closing a tab or the window.
    Confirming,
    /// Releasing WebViews before the window goes (see [`Workspace::close_window`]).
    Releasing,
    /// Moving a tab into a window of its own (see [`Workspace::detach`]).
    Moving,
}

pub(super) fn watch_close_button(window: &mut Window, cx: &mut Context<Workspace>) {
    let this = cx.entity().downgrade();
    window.on_window_should_close(cx, move |window, cx| {
        this.update(cx, |workspace, cx| workspace.close_button(window, cx))
            .unwrap_or(true)
    });
}

impl Workspace {
    /// New files may become tabs, and tabs be selected, only while nothing is closing
    /// and no prompt is open: the keyboard must stay with the prompt.
    pub(super) fn accepts_files(&self) -> bool {
        self.close_state == CloseState::Idle && self.prompts == 0
    }

    /// Files open here stay open (the window is not releasing its WebViews to close).
    pub(super) fn keeps_files(&self) -> bool {
        self.close_state != CloseState::Releasing
    }

    /// Something is being closed or asked about; a new close must wait.
    fn busy(&self, window: &Window) -> bool {
        self.close_state != CloseState::Idle || window.has_active_prompt()
    }

    pub(super) fn close_tab(&mut self, _: &CloseTab, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(tab) = self.tabs.active_item() {
            let id = tab.id();
            if !self.busy(window) && self.is_composing(cx) {
                self.after_composition(window, cx, move |this, window, cx| {
                    this.close(id, window, cx);
                });
                return;
            }
            self.close(id, window, cx);
        } else if self.blank && !self.busy(window) {
            self.close_window(window, cx);
        }
    }

    /// Close one tab, after asking about unsaved edits. The last tab closes the window.
    pub(super) fn close(&mut self, tab: EntityId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(entry) = self.position_of(tab).and_then(|index| self.tabs.get(index)) else {
            return;
        };
        match entry.document().cloned() {
            Some(document) => self.close_document(document, window, cx),
            // There is nothing to ask about.
            None if !self.busy(window) => self.remove_tab(tab, window, cx),
            None => {}
        }
    }

    fn close_document(
        &mut self,
        document: Entity<DocumentView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy(window) {
            return;
        }
        self.close_state = CloseState::Confirming;
        let tab = document.entity_id();
        let mut decision = document.update(cx, |document, cx| document.confirm_close(window, cx));
        cx.spawn_in(window, async move |this, cx| {
            while let Some(dropped) = Dropped::by(tab, decision.await.unwrap_or(Closing::Stays)) {
                let again = this.update_in(cx, |this, window, cx| {
                    // Text being composed is no edit yet, and would be lost.
                    if document.read(cx).is_composing(cx) {
                        this.close_state = CloseState::Idle;
                        return None;
                    }
                    // Edited since: that is asked about too.
                    if this.unsettled(&dropped, cx).contains(&document) {
                        return Some(
                            document.update(cx, |document, cx| document.confirm_close(window, cx)),
                        );
                    }
                    this.close_state = CloseState::Idle;
                    this.remove_tab(tab, window, cx);
                    None
                });
                match again {
                    Ok(Some(again)) => decision = again,
                    _ => return,
                }
            }
            let _ = this.update(cx, |this, _| this.close_state = CloseState::Idle);
        })
        .detach();
    }

    pub(super) fn remove_tab(
        &mut self,
        tab: EntityId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self.position_of(tab) else {
            return;
        };
        let only = self.tabs.len() == 1;
        if only
            && let Some(TabContent::Settings {
                from_blank: true, ..
            }) = self.tabs.get(index).map(|tab| &tab.content)
        {
            self.tabs.remove(index);
            self.blank = true;
            self.focus_handle.focus(window, cx);
            self.update_title(window, cx);
            cx.notify();
            return;
        }
        if only {
            self.close_window(window, cx);
            return;
        }
        let closing_active = self.tabs.active() == Some(index);
        if closing_active {
            self.show_active(false, window, cx);
        }
        let closing_settings = self.shows_settings();
        // A WebView dropped while its window is open is released by gpui-webview.
        self.tabs.remove(index);
        if closing_active {
            // The settings were a look aside. Without that document, the next tab is shown.
            if closing_settings
                && let Some(before) = self.last_document.and_then(|id| self.position_of(id))
            {
                self.tabs.select(before);
            }
            self.show_active(true, window, cx);
        }
        self.update_title(window, cx);
        cx.notify();
    }

    /// Whether text is being composed that closing would lose: it is no edit yet. On Linux
    /// the patched GPUI ends a composition before closing (`vendor/README.md`).
    pub(super) fn is_composing(&self, cx: &App) -> bool {
        cfg!(target_os = "macos")
            && self
                .active_document()
                .is_some_and(|document| document.read(cx).is_composing(cx))
    }

    /// End the composition, which leaves its text in the document as an edit, and then do
    /// `action`. Should it not end, nothing is done: the text stays.
    fn after_composition(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
        action: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let handle = window.window_handle();
        cx.spawn_in(window, async move |this, cx| {
            input_order::leave_composition(handle, cx);
            let _ = this.update_in(cx, |this, window, cx| {
                if !this.is_composing(cx) {
                    action(this, window, cx);
                }
            });
        })
        .detach();
    }

    /// The window's close button. Returns whether the window may close right away.
    fn close_button(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.busy(window) || !self.is_composing(cx) {
            return self.request_close(window, cx);
        }
        self.after_composition(window, cx, move |this, window, cx| {
            if this.request_close(window, cx) {
                this.close_window(window, cx);
            }
        });
        false
    }

    /// Ask about the tabs with unsaved edits (all of them in one prompt when there are several,
    /// as Zed and VS Code do), then close. Returns whether the window may close right away.
    fn request_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.busy(window) {
            return false;
        }
        let documents: Vec<_> = self.documents().cloned().collect();
        let dirty: Vec<_> = documents
            .iter()
            .filter(|document| document.read(cx).is_dirty())
            .cloned()
            .collect();
        let has_webview = documents
            .iter()
            .any(|document| document.read(cx).has_webview());
        if dirty.is_empty() && !has_webview {
            return true;
        }
        self.close_state = CloseState::Confirming;
        let mut answer = self.ask_about(dirty, window, cx);
        cx.spawn_in(window, async move |this, cx| {
            let mut dropped = Dropped::default();
            while let Some(more) = answer.await {
                dropped = dropped.and(more);
                let again = this.update_in(cx, |this, window, cx| {
                    this.close_or_ask_again(&dropped, window, cx)
                });
                match again {
                    Ok(Some(again)) => answer = again,
                    _ => return,
                }
            }
            let _ = this.update(cx, |this, cx| {
                this.close_state = CloseState::Idle;
                cx.notify();
            });
        })
        .detach();
        false
    }

    /// Close the window, all of whose tabs were asked about. But a document can be used while the
    /// next one's file dialog is open: what was edited since its answer is asked about again.
    fn close_or_ask_again(
        &mut self,
        dropped: &Dropped,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Task<Option<Dropped>>> {
        // Text being composed is no edit yet, and would be lost.
        if self.is_composing(cx) {
            return Some(Task::ready(None));
        }
        let left = self.unsettled(dropped, cx);
        if !left.is_empty() {
            return Some(self.ask_about(left, window, cx));
        }
        self.close_window(window, cx);
        None
    }

    /// Ask about the unsaved edits of `dirty`, and save those that are to be saved.
    /// Resolves to those that are to be lost, or `None` if one of them is to stay.
    pub(super) fn ask_about(
        &mut self,
        dirty: Vec<Entity<DocumentView>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<Option<Dropped>> {
        if dirty.len() > 1 {
            return self.ask_about_all(dirty, window, cx);
        }
        let Some(document) = dirty.into_iter().next() else {
            return Task::ready(Some(Dropped::default()));
        };
        self.show_document(&document, window, cx);
        let decision = document.update(cx, |document, cx| document.confirm_close(window, cx));
        let id = document.entity_id();
        cx.spawn(async move |_, _| Dropped::by(id, decision.await.unwrap_or(Closing::Stays)))
    }

    /// One prompt for several tabs with unsaved edits: save them all, drop them all, or
    /// keep the window.
    fn ask_about_all(
        &mut self,
        dirty: Vec<Entity<DocumentView>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<Option<Dropped>> {
        let paths: Vec<PathBuf> = dirty
            .iter()
            .map(|document| {
                let document = document.read(cx);
                let untitled = || PathBuf::from(document.name());
                document.path().map_or_else(untitled, Path::to_path_buf)
            })
            .collect();
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let untitled = dirty
            .iter()
            .any(|document| document.read(cx).path().is_none());
        let changes = if untitled { "" } else { "に加えた変更" };
        let message = format!("次の {} ファイル{changes}を保存しますか？", dirty.len());
        let detail = format!(
            "{}\n\n{LOST_UNLESS_SAVED}",
            ne_core::unsaved::file_list(&paths, home.as_deref())
        );
        let answers = [
            PromptButton::ok("すべて保存"),
            PromptButton::new("すべて保存しない"),
            PromptButton::cancel("キャンセル"),
        ];
        self.prompt_shown(true, cx);
        let answer = window.prompt(PromptLevel::Warning, &message, Some(&detail), &answers, cx);
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await.ok();
            let _ = this.update(cx, |this, cx| this.prompt_shown(false, cx));
            match answer {
                Some(0) => Self::save_all(&this, &dirty, cx).await,
                Some(1) => Some(Self::drop_all(&dirty, cx)),
                _ => None,
            }
        })
    }

    /// The edits that `documents` have now are to be lost.
    fn drop_all(documents: &[Entity<DocumentView>], cx: &mut AsyncWindowContext) -> Dropped {
        let edits = |document: &Entity<DocumentView>| {
            let edits = document.read_with(cx, |document, _| document.edits());
            Dropped::by(document.entity_id(), Closing::Dropped(edits))
        };
        documents
            .iter()
            .filter_map(edits)
            .fold(Dropped::default(), Dropped::and)
    }

    /// Save each document in turn, as saving before closing one tab does (asking, if
    /// another program changed its file, whether to overwrite it; the document shows its
    /// tab before it asks, `DocumentEvent::Show`). At the first that stays unsaved (it
    /// could not be saved, which is said, or the user cancelled), stop and show its tab:
    /// the window stays. Resolves as [`Self::ask_about`] does.
    async fn save_all(
        this: &WeakEntity<Self>,
        documents: &[Entity<DocumentView>],
        cx: &mut AsyncWindowContext,
    ) -> Option<Dropped> {
        let mut dropped = Dropped::default();
        for document in documents {
            let saved = this.update_in(cx, |_, window, cx| {
                if !document.read(cx).is_dirty() {
                    return None;
                }
                Some(document.update(cx, |document, cx| document.save_for_close(window, cx)))
            });
            let closing = match saved {
                Ok(None) => continue,
                Ok(Some(saved)) => saved.await.unwrap_or(Closing::Stays),
                Err(_) => Closing::Stays,
            };
            let Some(more) = Dropped::by(document.entity_id(), closing) else {
                let _ = this.update_in(cx, |this, window, cx| {
                    this.show_document(document, window, cx)
                });
                return None;
            };
            dropped = dropped.and(more);
        }
        Some(dropped)
    }

    pub(super) fn show_document(
        &mut self,
        document: &Entity<DocumentView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(index) = self.position_of(document.entity_id()) {
            self.select(index, window, cx);
        }
    }

    /// Close the window, releasing WebViews first: closing the window destroys GPUI's X11
    /// windows, the WebViews' surfaces and Wry's windows inside them among them, and a
    /// WebView dropped after that unmaps a window that no longer exists, which GDK turns
    /// into an abort. So take the WebViews out, redraw so the last frame lets go of them
    /// too, wait until they have been released, then remove the window (which does not
    /// ask the close button again). Fixed in GPUI Fast by longbridge/gpui-fast#277
    /// (approved, unreleased).
    pub(super) fn close_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_state = CloseState::Releasing;
        let documents: Vec<_> = self.documents().cloned().collect();
        let released: Vec<WeakEntity<WebView>> = documents
            .iter()
            .filter_map(|document| document.update(cx, |document, cx| document.take_webview(cx)))
            .collect();
        if released.is_empty() {
            window.remove_window();
            return;
        }
        cx.notify();
        window.refresh();
        let handle = window.window_handle();
        cx.spawn(async move |_, cx| {
            let started = std::time::Instant::now();
            // Each tick also lets GPUI draw and flush, which drops released entities.
            while released.iter().any(|webview| webview.upgrade().is_some())
                && started.elapsed() < Duration::from_secs(2)
            {
                cx.background_executor()
                    .timer(Duration::from_millis(16))
                    .await;
            }
            cx.background_executor()
                .timer(Duration::from_millis(16))
                .await;
            let _ = handle.update(cx, |_, window, _| window.remove_window());
        })
        .detach();
    }
}
