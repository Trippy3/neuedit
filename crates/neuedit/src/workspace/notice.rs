//! A card under the tabs that says why something asked for was not done. It needs no
//! answer: unlike a prompt it takes no keys from the text being typed, and it goes by
//! itself or with its button. On the status line it was not noticed.

use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex};
use gpui_kit::*;

use super::Workspace;
use crate::theme;

const SHOWN_FOR: Duration = Duration::from_secs(6);

pub(super) struct Notice {
    message: SharedString,
    /// Takes the notice away. Dropped with it, so that it never takes a later one.
    _end: Task<()>,
}

impl Workspace {
    /// Show `message` for a moment, in place of any other notice.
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
    /// The notice's card, in the middle of the window's width.
    pub(super) fn notice_card(&self, cx: &mut Context<Self>) -> Option<Div> {
        let notice = self.notice.as_ref()?;
        let yellow: Hsla = rgb(theme::YELLOW).into();
        let close = Button::new("notice-close")
            .ghost()
            .xsmall()
            .label("×")
            .tooltip("閉じる")
            .on_click(cx.listener(|this, _, _, cx| {
                this.notice = None;
                cx.notify();
            }));
        let card = h_flex()
            .id("notice")
            .role(Role::Alert)
            .aria_label(notice.message.clone())
            .occlude()
            .max_w_full()
            .gap_3()
            .px_4()
            .py_3()
            .rounded_lg()
            .border_1()
            .border_color(yellow)
            .bg(cx.theme().popover.blend(yellow.opacity(0.18)))
            .text_color(cx.theme().popover_foreground)
            .shadow_lg()
            .child(Icon::new(IconName::TriangleAlert).text_color(yellow))
            .child(
                div()
                    .min_w_0()
                    .text_sm()
                    .font_weight(FontWeight::BOLD)
                    .child(notice.message.clone()),
            )
            .child(close);
        Some(div().w_full().flex().justify_center().px_4().child(card))
    }
}
