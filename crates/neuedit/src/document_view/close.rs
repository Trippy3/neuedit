//! Closing a document window: ask about unsaved edits, release the WebView first.

use std::time::Duration;

use gpui_kit::*;
use ne_core::kind::Mode;

use super::{DocumentView, file_name};

impl DocumentView {
    /// The window's close button. Unsaved edits ask first; a WebView is released before
    /// the window goes (see [`Self::close`]). Returns whether the window may close now.
    pub(super) fn request_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.closing {
            return true;
        }
        if self.dirty {
            // The prompt is drawn in the window, and the WebView would cover it.
            self.set_webview_visible(false, cx);
            let message = format!(
                "{} は変更されています。保存しますか？",
                file_name(&self.path)
            );
            let answers = ["保存して閉じる", "保存しないで閉じる", "キャンセル"];
            let answer = window.prompt(PromptLevel::Warning, &message, None, &answers, cx);
            cx.spawn_in(window, async move |this, cx| {
                let answer = answer.await.ok();
                this.update_in(cx, |this, window, cx| match answer {
                    Some(0) => match this
                        .expected_on_disk()
                        .map(|expected| this.write(expected, window, cx))
                        .unwrap_or(Ok(()))
                    {
                        Ok(()) => this.close(window, cx),
                        Err(error) => {
                            this.set_webview_visible(this.mode == Mode::View, cx);
                            this.report(
                                &format!("保存できなかったので、閉じませんでした。{error}"),
                                window,
                                cx,
                            );
                        }
                    },
                    Some(1) => this.close(window, cx),
                    _ => this.set_webview_visible(this.mode == Mode::View, cx),
                })
                .ok();
            })
            .detach();
            return false;
        }
        if self.webview.is_some() {
            self.close(window, cx);
            return false;
        }
        true
    }

    /// Close the window. With a WebView, release it first: closing the window destroys
    /// GPUI's X11 windows, the WebView's surface and Wry's windows inside it among them,
    /// and a WebView dropped after that unmaps a window that no longer exists, which GDK
    /// turns into an abort. So take the WebView out, redraw so the last frame lets go of it
    /// too, wait until it has been released, then close. Fixed in GPUI Fast by
    /// longbridge/gpui-fast#277 (approved, unreleased).
    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.closing = true;
        let Some(webview) = self.webview.take() else {
            window.remove_window();
            return;
        };
        let released = webview.downgrade();
        drop(webview);
        cx.notify();
        window.refresh();
        let handle = window.window_handle();
        cx.spawn(async move |_, cx| {
            let started = std::time::Instant::now();
            // Each tick also lets GPUI draw and flush, which drops released entities.
            while released.upgrade().is_some() && started.elapsed() < Duration::from_secs(2) {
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
