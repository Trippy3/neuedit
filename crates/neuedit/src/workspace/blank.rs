//! What a window without a file shows: how to open one.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use ne_core::shortcut::{self, Shortcut};

use super::Workspace;
use crate::actions::OpenFiles;
use crate::assets::{LOGO_DARK, LOGO_LIGHT, LOGO_SIZE};

impl Workspace {
    pub(super) fn blank_view(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let keys = shortcut::label(Shortcut::OpenFiles, cfg!(target_os = "macos"));
        let logo = if cx.theme().is_dark() {
            LOGO_DARK
        } else {
            LOGO_LIGHT
        };
        let (width, height) = LOGO_SIZE;
        v_flex()
            .id("blank")
            .track_focus(&self.focus_handle)
            .size_full()
            .items_center()
            .justify_center()
            .gap_2()
            .child(img(logo).w(px(width)).h(px(height)).flex_none().mb_4())
            .child(
                Button::new("blank-open")
                    .primary()
                    .icon(IconName::FolderOpen)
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
