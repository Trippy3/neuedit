//! The guide to a newer version, over the window.

use futures::channel::oneshot;
use gpui_kit::*;

use super::Workspace;
use crate::actions::ShowUpdate;
use crate::update::{self, guide};

impl Workspace {
    pub(super) fn show_update(
        &mut self,
        _: &ShowUpdate,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(newer) = update::newer(cx).filter(|_| !window.has_active_prompt()) else {
            return;
        };
        guide::prepare(newer, cx);
        let answers = [PromptButton::cancel("閉じる")];
        // Its words are the guide's own (`prompt::build`).
        let closed = window.prompt(PromptLevel::Info, "", None, &answers, cx);
        self.covered_until(closed, cx);
    }

    /// A prompt that asks nothing is open until `closed`, in whatever way.
    pub(super) fn covered_until(
        &mut self,
        closed: oneshot::Receiver<usize>,
        cx: &mut Context<Self>,
    ) {
        self.prompt_shown(true, cx);
        cx.spawn(async move |this, cx| {
            let _ = closed.await;
            let _ = this.update(cx, |this, cx| this.prompt_shown(false, cx));
        })
        .detach();
    }
}
