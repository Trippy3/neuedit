//! A short message on the status line, for what needs no answer: unlike a prompt it takes
//! no keys from the text being typed. It goes by itself.

use std::time::Duration;

use gpui_kit::*;

use super::Workspace;

const SHOWN_FOR: Duration = Duration::from_secs(6);

pub(super) struct Notice {
    pub(super) message: SharedString,
    /// Takes the notice away. Dropped with it, so that it never takes a later one.
    _end: Task<()>,
}

impl Workspace {
    /// Tell `message` on the status line for a moment, in place of any other notice.
    pub(super) fn notify_user(&mut self, message: impl Into<SharedString>, cx: &mut Context<Self>) {
        let end = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SHOWN_FOR).await;
            let _ = this.update(cx, |this, cx| {
                this.notice = None;
                cx.notify();
            });
        });
        self.notice = Some(Notice {
            message: message.into(),
            _end: end,
        });
        cx.notify();
    }
}
