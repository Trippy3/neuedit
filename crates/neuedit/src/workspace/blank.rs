//! What a window without a file shows: how to open one.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use ne_core::shortcut::{self, Shortcut};

use super::Workspace;
use crate::actions::{OpenFiles, ToggleTheme};
use crate::theme;

impl Workspace {
    pub(super) fn blank_view(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let keys = shortcut::label(Shortcut::OpenFiles, cfg!(target_os = "macos"));
        v_flex()
            .id("blank")
            .track_focus(&self.focus_handle)
            // With a file, its document does this.
            .on_action(|_: &ToggleTheme, window, cx| theme::toggle(window, cx))
            .size_full()
            .items_center()
            .justify_center()
            .gap_4()
            .child(
                div()
                    .text_2xl()
                    .text_color(cx.theme().muted_foreground)
                    .child("Neu Edit"),
            )
            .child(
                Button::new("blank-open")
                    .primary()
                    .label("ファイルを開く")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.choose_files(&OpenFiles, window, cx);
                    })),
            )
            .when_some(keys, |this, keys| {
                this.child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(keys),
                )
            })
    }
}
