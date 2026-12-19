//! Closing tabs and the window, one close at a time.

use std::time::Duration;

use gpui_kit::*;
use gpui_webview::WebView;

use super::Workspace;
use crate::actions::CloseTab;
use crate::document_view::DocumentView;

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
        this.update(cx, |workspace, cx| workspace.request_close(window, cx))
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
            let document = tab.document.clone();
            self.close_document(document, window, cx);
        }
    }

    /// Close one tab, after asking about unsaved edits. The last tab closes the window.
    pub(super) fn close_document(
        &mut self,
        document: Entity<DocumentView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy(window) {
            return;
        }
        self.close_state = CloseState::Confirming;
        let decision = document.update(cx, |document, cx| document.confirm_close(window, cx));
        cx.spawn_in(window, async move |this, cx| {
            let close = decision.await == Ok(true);
            let _ = this.update_in(cx, |this, window, cx| {
                this.close_state = CloseState::Idle;
                if close {
                    this.remove_document(&document, window, cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn remove_document(
        &mut self,
        document: &Entity<DocumentView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self.tabs.position(|tab| &tab.document == document) else {
            return;
        };
        if self.tabs.len() == 1 {
            self.close_window(window, cx);
            return;
        }
        let closing_active = self.tabs.active() == Some(index);
        if closing_active {
            self.show_active(false, window, cx);
        }
        // A WebView dropped while its window is open is released by gpui-webview.
        self.tabs.remove(index);
        if self.tabs.len() == 1 {
            self.set_in_tabs(false, cx);
        }
        if closing_active {
            self.show_active(true, window, cx);
        }
        self.update_title(window, cx);
        cx.notify();
    }

    /// The window's close button: ask about each tab with unsaved edits, in turn, then
    /// close. Returns whether the window may close right away.
    fn request_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.busy(window) {
            return false;
        }
        let documents: Vec<_> = self.tabs.iter().map(|tab| tab.document.clone()).collect();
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
        cx.spawn_in(window, async move |this, cx| {
            for document in dirty {
                let decision = this.update_in(cx, |this, window, cx| {
                    if let Some(index) = this.tabs.position(|tab| tab.document == document) {
                        this.select(index, window, cx);
                    }
                    document.update(cx, |document, cx| document.confirm_close(window, cx))
                });
                let close = match decision {
                    Ok(decision) => decision.await == Ok(true),
                    Err(_) => false,
                };
                if !close {
                    let _ = this.update(cx, |this, _| this.close_state = CloseState::Idle);
                    return;
                }
            }
            let _ = this.update_in(cx, |this, window, cx| this.close_window(window, cx));
        })
        .detach();
        false
    }

    /// Close the window, releasing WebViews first: closing the window destroys GPUI's X11
    /// windows, the WebViews' surfaces and Wry's windows inside them among them, and a
    /// WebView dropped after that unmaps a window that no longer exists, which GDK turns
    /// into an abort. So take the WebViews out, redraw so the last frame lets go of them
    /// too, wait until they have been released, then remove the window (which does not
    /// ask the close button again). Fixed in GPUI Fast by longbridge/gpui-fast#277
    /// (approved, unreleased).
    fn close_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_state = CloseState::Releasing;
        let documents: Vec<_> = self.tabs.iter().map(|tab| tab.document.clone()).collect();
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
