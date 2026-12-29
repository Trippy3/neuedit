//! The buttons over a picture: zooming can be found without knowing the keys. They come
//! with the pointer and go again, so that nothing covers what is looked at.

use std::time::{Duration, Instant};

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Selectable as _, Sizable as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use ne_core::shortcut::Shortcut;
use ne_core::status;

use super::PictureView;
use crate::workspace::tip;

/// How long they stay once the pointer rests.
const STAY: Duration = Duration::from_millis(2500);

/// Whether the buttons are there.
#[derive(Default)]
pub(super) struct Controls {
    /// The pointer moved last then.
    moved: Option<Instant>,
    /// It is on them: they stay.
    pointed_at: bool,
    /// Takes them away.
    going: Option<Task<()>>,
}

impl PictureView {
    /// Show the buttons, for a while.
    pub(super) fn show_controls(&mut self, cx: &mut Context<Self>) {
        self.controls.moved = Some(Instant::now());
        if self.controls.going.is_some() {
            return;
        }
        cx.notify();
        self.controls.going = Some(cx.spawn(async move |this, cx| {
            let mut wait = STAY;
            loop {
                cx.background_executor().timer(wait).await;
                let left = this.update(cx, |this, cx| this.controls_left(cx));
                match left {
                    Ok(Some(left)) => wait = left,
                    Ok(None) | Err(_) => break,
                }
            }
        }));
    }

    /// How much longer they stay. `None`: they are gone now.
    fn controls_left(&mut self, cx: &mut Context<Self>) -> Option<Duration> {
        if self.controls.pointed_at {
            return Some(STAY);
        }
        let rested = self.controls.moved.map(|moved| moved.elapsed());
        let left = rested.and_then(|rested| STAY.checked_sub(rested));
        if let Some(left) = left.filter(|left| !left.is_zero()) {
            return Some(left);
        }
        self.controls = Controls::default();
        cx.notify();
        None
    }

    /// The buttons at the bottom of the picture, while they are to be seen.
    pub(super) fn controls(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        self.controls.moved?;
        let size = self.size.filter(|_| self.is_held())?;
        let zoom = status::zoom_label(self.shown(size).zoom);
        let button = |id: &'static str, name, shortcut| {
            Button::new(id).small().ghost().tooltip(tip(name, shortcut))
        };
        let bar = h_flex()
            .id("picture-controls")
            // Pressing between the buttons is not dragging the picture.
            .occlude()
            .on_hover(cx.listener(|this, over: &bool, _, cx| {
                this.controls.pointed_at = *over;
                this.show_controls(cx);
            }))
            .p_1()
            .gap_1()
            .items_center()
            .rounded(cx.theme().radius_lg)
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().popover)
            .text_color(cx.theme().popover_foreground)
            .shadow_md()
            .child(
                button("zoom-out", "縮小", Shortcut::ZoomOut)
                    .icon(IconName::ZoomOut)
                    .on_click(cx.listener(|this, _, _, cx| this.zoom_step(false, cx))),
            )
            // As wide as the longest, or the buttons would move under the pointer.
            .child(div().w(px(52.)).text_sm().text_center().child(zoom))
            .child(
                button("zoom-in", "拡大", Shortcut::ZoomIn)
                    .icon(IconName::ZoomIn)
                    .on_click(cx.listener(|this, _, _, cx| this.zoom_step(true, cx))),
            )
            .child(div().w(px(1.)).h_4().bg(cx.theme().border))
            .child(
                button("own-size", "実際のサイズ", Shortcut::OwnSize)
                    .label("1:1")
                    .on_click(cx.listener(|this, _, _, cx| this.own_size(cx))),
            )
            .child(
                button("fit", fit_name(), Shortcut::ZoomToFit)
                    .icon(IconName::Maximize)
                    .selected(self.placement.fits())
                    .on_click(cx.listener(|this, _, _, cx| this.zoom_to_fit(cx))),
            );
        Some(
            div()
                .absolute()
                .bottom_4()
                .w_full()
                .flex()
                .justify_center()
                .child(bar)
                .when(self.drag.is_some(), |this| this.invisible()),
        )
    }
}

/// As the menus of the system write it.
pub fn fit_name() -> &'static str {
    if cfg!(target_os = "macos") {
        "ウインドウに合わせる"
    } else {
        "ウィンドウに合わせる"
    }
}
