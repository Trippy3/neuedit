//! The band above a document whose file another program changed or deleted while it
//! held unsaved edits (Kate and GNOME Text Editor show one too). The tab's dot is easy to
//! miss; the band says what happened and, for a change, offers to take the file's new
//! text now rather than only when saving asks. It stays until saving or reloading
//! settles it. An unedited document is reloaded quietly and gets no band.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex};
use gpui_kit::*;

use super::{DiskStatus, DocumentView, file_name};
use crate::theme;

impl DocumentView {
    /// The band's button appears where text was, and dropping edits cannot be undone:
    /// ask first. The prompt opens on cancel (no `Ok` button), as when saving asks.
    fn confirm_discard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let message = format!(
            "このタブで加えた編集を破棄して、{} を読み直しますか？",
            file_name(&self.place.path)
        );
        let answers = [
            PromptButton::new("編集を破棄"),
            PromptButton::cancel("キャンセル"),
        ];
        let answer = self.ask(
            PromptLevel::Warning,
            &message,
            Some("破棄した編集は元に戻せません。"),
            &answers,
            window,
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            if answer.await == Some(0) {
                let _ = this.update_in(cx, |this, window, cx| this.discard_and_reload(window, cx));
            }
        })
        .detach();
    }

    pub(super) fn disk_banner(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        // A picture has no edits at stake: its tab and the status line tell enough.
        if self.pictured.is_some() {
            return None;
        }
        let note = self.disk.note()?;
        let reload = matches!(self.disk, DiskStatus::Changed).then(|| {
            Button::new("disk-banner-reload")
                .small()
                .outline()
                .label("編集を破棄して読み直す")
                .on_click(cx.listener(|this, _, window, cx| this.confirm_discard(window, cx)))
        });
        let yellow = rgb(theme::YELLOW);
        Some(
            h_flex()
                .flex_none()
                .gap_2()
                .px_4()
                .py_2()
                .border_b_1()
                .border_color(yellow)
                .bg(rgba((theme::YELLOW << 8) | 0x1f))
                .text_sm()
                .text_color(cx.theme().foreground)
                .child(
                    Icon::new(IconName::TriangleAlert)
                        .small()
                        .text_color(yellow),
                )
                .child(div().flex_1().min_w_0().child(note))
                .children(reload)
                .into_any_element(),
        )
    }
}
