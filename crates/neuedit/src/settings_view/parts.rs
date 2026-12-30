//! The parts of the settings. They are drawn here and not taken from GPUI Kit, whose own have
//! other sizes and colours.

use gpui_kit::base::A11yDisabledExt as _;
use gpui_kit::component::h_flex;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use ne_core::config::{FontSize, ThemeSetting};
use ne_core::update::Version;

use super::theme_picture::{Shown, picture};
use super::{CONTROLS, Control, Frame, SettingsView};
use crate::assets::{ICON_MINUS, ICON_PLUS, ICON_TICK};
use crate::look::{icon, small_shadow};
use crate::settings;
use crate::update::News;

/// How much of what is behind it covers what cannot be used now.
const VEIL: f32 = 0.51;
const PICTURE_RADIUS: Pixels = px(8.);
const BUTTON_RADIUS: Pixels = px(5.);

/// Over what cannot be used now, and `around` it as far as that reaches. GPUI's `opacity` would
/// let each part of it show those beneath.
fn veil(enabled: bool, ground: Hsla, around: Pixels, radius: Pixels) -> Option<Div> {
    (!enabled).then(|| {
        div()
            .absolute()
            .inset(-around)
            .rounded(radius)
            .bg(ground.opacity(VEIL))
    })
}

pub(super) fn label(text: &'static str, frame: &Frame) -> Div {
    div()
        // One line. GPUI would make it a whole number of pixels, and the rows add up.
        .h(px(22.5))
        .text_size(px(15.))
        .font_weight(FontWeight::BOLD)
        .text_color(frame.look.heading)
        .child(text)
}

pub(super) fn note(text: impl Into<SharedString>, frame: &Frame) -> Div {
    div()
        .mt(px(3.))
        .text_size(px(13.))
        .line_height(relative(1.6))
        .text_color(frame.look.note)
        .child(text.into())
}

/// What it is for at the left, and the control at the right.
pub(super) fn row(frame: &Frame) -> Div {
    h_flex()
        .justify_between()
        .when(frame.room.narrow, |this| this.flex_wrap())
        .gap(if frame.room.narrow { px(7.) } else { px(14.) })
}

/// The same for two choices, which take a line of their own in a narrow window.
pub(super) fn choice_row(frame: &Frame) -> Div {
    if frame.room.narrow {
        div().flex().flex_col().items_start().gap(px(7.))
    } else {
        row(frame)
    }
}

/// The first row of a group, with a line above it.
pub(super) fn below_line(frame: &Frame) -> Div {
    let (above, below) = frame.room.around_line();
    div()
        .mt(above)
        .pt(below)
        .border_t_1()
        .border_color(frame.look.line)
}

impl SettingsView {
    /// A place to press for `control`, called `name`.
    fn pressable(
        &self,
        control: Control,
        name: impl Into<SharedString>,
        enabled: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let index = CONTROLS.iter().position(|(of, _)| *of == control);
        let handle = self.handle(control).clone().tab_stop(enabled);
        div()
            .id(("settings-control", index.unwrap_or_default()))
            .track_focus(&handle)
            .role(Role::Button)
            .aria_label(name)
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .when(enabled, |this| {
                this.cursor_pointer()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.press(control, window, cx);
                    }))
            })
    }

    pub(super) fn banner(
        &self,
        told: String,
        frame: &Frame,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let look = &frame.look;
        // There may be none yet, where none can be made.
        let there = settings::path(cx).is_some_and(|path| path.is_file());
        let open = there.then(|| {
            self.pressable(Control::OpenFile, "設定ファイルを開く", true, cx)
                .min_h(px(32.))
                .px(px(4.))
                .rounded(BUTTON_RADIUS)
                .text_size(px(13.))
                .text_color(look.accent)
                .hover(|style| style.underline())
                .child("設定ファイルを開く")
                .children(look.ring(
                    self.handle(Control::OpenFile),
                    &self.keyboard,
                    BUTTON_RADIUS,
                    px(0.),
                    window,
                ))
        });
        row(frame)
            .mt(px(14.))
            .border_l_3()
            .border_color(look.warning)
            .bg(look.panel)
            .text_color(look.warning)
            .px(px(14.))
            .py(px(9.))
            .child(
                div()
                    .id("settings-problem")
                    .role(Role::Alert)
                    .min_w_0()
                    .child(told),
            )
            .children(open)
    }

    pub(super) fn theme_card(
        &self,
        theme: ThemeSetting,
        frame: &Frame,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let look = &frame.look;
        let picked = frame.config.theme == theme;
        let (name, shown) = match theme {
            ThemeSetting::System => ("システム", Shown::Both),
            ThemeSetting::Light => ("ライト", Shown::Light),
            ThemeSetting::Dark => ("ダーク", Shown::Dark),
        };
        let control = Control::Theme(theme);
        let enabled = frame.problem.is_none();
        let tick = div()
            .absolute()
            .top(px(6.))
            .right(px(6.))
            .flex()
            .items_center()
            .justify_center()
            .size(px(19.))
            .rounded_full()
            .border_1()
            .border_color(white().opacity(0.6))
            .bg(look.switch_on)
            .child(icon(ICON_TICK, px(13.), white()));
        let group = SharedString::from(name);
        let name_size = if frame.room.narrow { px(12.) } else { px(13.) };
        let (line, hovered) = (look.line, look.note);
        let card = div()
            .relative()
            .w_full()
            .h(frame.room.picture)
            .rounded(PICTURE_RADIUS)
            .border_1()
            .border_color(if picked { look.ground } else { line })
            .when(enabled && !picked, |this| {
                this.group_hover(group.clone(), |style| style.border_color(hovered))
            })
            .child(picture(
                shown,
                frame.room.picture - px(2.),
                PICTURE_RADIUS - px(1.),
            ))
            .when(picked, |this| {
                this.child(look.frame(PICTURE_RADIUS, px(0.), px(1.)))
                    .child(tick)
            });
        self.pressable(control, name, enabled, cx)
            .group(group)
            .aria_toggled(toggled(picked))
            .flex_col()
            .flex_1()
            .min_w_0()
            .child(card)
            .child(
                div()
                    .mt(px(7.))
                    .h(name_size * 1.5)
                    .text_size(name_size)
                    .when(picked, |this| {
                        this.text_color(look.accent).font_weight(FontWeight::BOLD)
                    })
                    .child(name),
            )
            // As far as the frame of the one that is picked.
            .children(veil(enabled, look.ground, px(3.), px(0.)))
            .children(look.ring(
                self.handle(control),
                &self.keyboard,
                BUTTON_RADIUS,
                px(0.),
                window,
            ))
            .a11y_disabled(!enabled)
    }

    pub(super) fn stepper(
        &self,
        frame: &Frame,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let look = &frame.look;
        let size = frame.config.font_size;
        let button = |control, name: &'static str, path, more, cx: &mut Context<Self>| {
            let enabled = frame.problem.is_none() && more;
            self.pressable(control, name, enabled, cx)
                .w(px(34.))
                .h(px(32.))
                .rounded(BUTTON_RADIUS)
                .when(enabled, |this| this.hover(|style| style.bg(look.panel)))
                .tooltip(move |window, cx| Tooltip::new(name).build(window, cx))
                .child(icon(path, px(16.), look.text))
                .children(veil(enabled, look.ground, px(0.), BUTTON_RADIUS))
                .children(look.ring(
                    self.handle(control),
                    &self.keyboard,
                    BUTTON_RADIUS,
                    px(0.),
                    window,
                ))
                .a11y_disabled(!enabled)
        };
        let smaller = size > FontSize::LEAST;
        let larger = size < FontSize::MOST;
        h_flex()
            .flex_none()
            .rounded(px(6.))
            .border_1()
            .border_color(look.line)
            .child(button(
                Control::Smaller,
                "文字を小さく",
                ICON_MINUS,
                smaller,
                cx,
            ))
            .child(
                div()
                    .min_w(px(45.))
                    .text_center()
                    .child(size.pixels().to_string()),
            )
            .child(button(
                Control::Larger,
                "文字を大きく",
                ICON_PLUS,
                larger,
                cx,
            ))
    }

    /// Two choices beside each other, of which one is picked.
    pub(super) fn segments(
        &self,
        choices: [(Control, &'static str); 2],
        picked: Control,
        frame: &Frame,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let look = &frame.look;
        let enabled = frame.problem.is_none();
        let segment = |(control, name): (Control, &'static str)| {
            let is_picked = control == picked;
            self.pressable(control, name, enabled, cx)
                .aria_toggled(toggled(is_picked))
                .h(px(30.))
                .px(px(10.))
                .rounded(BUTTON_RADIUS)
                .text_size(px(13.))
                .whitespace_nowrap()
                .map(|this| match frame.room.narrow {
                    true => this.flex_1().min_w_0(),
                    false => this.min_w(px(105.)),
                })
                .map(|this| match is_picked {
                    true => this
                        .bg(look.picked)
                        .text_color(look.heading)
                        .font_weight(FontWeight::MEDIUM)
                        .shadow(small_shadow(0.145)),
                    false => this
                        .text_color(look.note)
                        .when(enabled, |this| this.hover(|style| style.bg(look.line))),
                })
                .child(name)
                .children(veil(enabled, look.panel, px(0.), BUTTON_RADIUS))
                .children(look.ring(
                    self.handle(control),
                    &self.keyboard,
                    BUTTON_RADIUS,
                    px(0.),
                    window,
                ))
                .a11y_disabled(!enabled)
        };
        h_flex()
            .flex_none()
            .p(px(3.))
            .rounded(px(7.))
            .bg(look.panel)
            .when(frame.room.narrow, |this| this.w_full())
            .children(choices.map(segment))
    }

    pub(super) fn switch(
        &self,
        frame: &Frame,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let look = &frame.look;
        let on = frame.config.update.check;
        let enabled = frame.problem.is_none();
        let (color, hovered) = if on {
            (look.switch_on, look.switch_on_hover)
        } else {
            (look.switch_off, look.switch_off_hover)
        };
        let knob = div()
            .size(px(16.))
            .rounded_full()
            .bg(look.knob)
            .shadow(small_shadow(0.25));
        self.pressable(Control::Automatic, "更新を自動で確認", enabled, cx)
            .role(Role::Switch)
            .aria_toggled(toggled(on))
            .w(px(38.))
            .h(px(22.))
            .p(px(3.))
            .rounded(px(11.))
            .bg(color)
            .when(enabled, |this| this.hover(|style| style.bg(hovered)))
            .map(|this| match on {
                true => this.justify_end(),
                false => this.justify_start(),
            })
            .child(knob)
            .children(veil(enabled, look.ground, px(0.), px(11.)))
            .children(look.ring(
                self.handle(Control::Automatic),
                &self.keyboard,
                px(11.),
                px(0.),
                window,
            ))
            .a11y_disabled(!enabled)
    }

    /// A quiet one: what is to be done next is beside it.
    pub(super) fn check_again(
        &self,
        news: News,
        frame: &Frame,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let look = &frame.look;
        let enabled = news != News::Asking;
        let does = if enabled { "再確認" } else { ASKING };
        self.pressable(Control::CheckAgain, does, enabled, cx)
            .min_h(px(32.))
            .px(px(8.))
            .rounded(BUTTON_RADIUS)
            .text_size(px(13.))
            .text_color(look.note)
            .when(enabled, |this| this.hover(|style| style.bg(look.panel)))
            .child(does)
            .children(look.ring(
                self.handle(Control::CheckAgain),
                &self.keyboard,
                BUTTON_RADIUS,
                px(0.),
                window,
            ))
            .a11y_disabled(!enabled)
    }

    pub(super) fn check_now(
        &self,
        news: News,
        newer: Option<Version>,
        frame: &Frame,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let look = &frame.look;
        // Asking has nothing to do with the settings file.
        let enabled = newer.is_some() || news != News::Asking;
        let does = match news {
            _ if newer.is_some() => "更新方法を見る",
            News::Unasked | News::Answered => "更新を確認",
            News::Asking => ASKING,
            News::Failed(_) => "もう一度確認",
        };
        self.pressable(Control::CheckNow, does, enabled, cx)
            .min_h(px(32.))
            .px(px(12.))
            .rounded(BUTTON_RADIUS)
            .border_1()
            .border_color(look.line)
            .when(enabled, |this| this.hover(|style| style.bg(look.panel)))
            .child(does)
            .children(veil(enabled, look.ground, px(1.), BUTTON_RADIUS))
            .children(look.ring(
                self.handle(Control::CheckNow),
                &self.keyboard,
                BUTTON_RADIUS,
                px(1.),
                window,
            ))
            .a11y_disabled(!enabled)
    }
}

const ASKING: &str = "確認中…";

fn toggled(on: bool) -> Toggled {
    if on { Toggled::True } else { Toggled::False }
}
