//! A picture shown on its own: fitted into the window, zoomed and moved.
//!
//! The file is read by the document ([`file`]), which follows it on disk. This holds what
//! was read, and lets go of it when it is closed or takes too much memory
//! ([`memory`]).

mod controls;
mod file;
mod paint;
mod tiles;

use std::rc::Rc;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use ne_core::picture::{Refusal, Size};
use ne_core::placement::{self, Area, Placement, Shown};
use ne_core::status;

pub use controls::fit_name;
pub use file::{Checked, Found, Read, check, is_gone};
use tiles::Unpacked;

use crate::picture::memory;

/// How far an arrow key and a line of the wheel go.
const LINE: f32 = 40.;
/// How far the wheel turns for the picture to become e times as large.
const WHEEL: f32 = 500.;

#[derive(Default)]
pub struct PictureView {
    /// `None` until it is read, and once it was let go of.
    picture: Option<Rc<Unpacked>>,
    /// What was read last: known also while the picture is not held.
    size: Option<Size>,
    file_bytes: u64,
    /// Why the file as it is now is not shown. A picture read before stays.
    refusal: Option<Refusal>,
    placement: Placement,
    /// Where it is drawn, and how many pixels of the screen one of the window's has.
    bounds: Bounds<Pixels>,
    scale: f32,
    drag: Option<Point<Pixels>>,
    /// The frame of a moving picture that is shown, and what goes on to the next.
    frame: usize,
    next: Option<Task<()>>,
    controls: controls::Controls,
    shown_by: memory::ShownBy,
    looked_at: u64,
}

impl PictureView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        memory::opened(cx.weak_entity(), cx);
        cx.on_release(|this, cx| this.let_go(cx)).detach();
        Self {
            scale: 1.,
            ..Self::default()
        }
    }

    /// Whether the picture is there to be drawn.
    pub fn is_held(&self) -> bool {
        self.picture.is_some()
    }

    /// Whether the file as it is now is not shown.
    pub fn is_refused(&self) -> bool {
        self.refusal.is_some()
    }

    /// Whether what is shown is from before the file changed.
    pub fn stays_old(&self) -> bool {
        self.is_refused() && self.is_held()
    }

    /// Free the picture's memory, the graphics card's too. It is read again when needed.
    fn let_go(&mut self, cx: &mut App) {
        let Some(picture) = self.picture.take() else {
            return;
        };
        for tile in picture.levels.iter().flat_map(|level| &level.tiles) {
            cx.drop_image(tile.pixels.clone(), None);
        }
    }

    /// The tab of `document`, which shows it, was selected or deselected.
    pub fn set_on_screen(&mut self, document: EntityId, shows: bool, cx: &mut Context<Self>) {
        if self.shown_by.set(document, shows) {
            self.looked_at = memory::now();
            self.drag = None;
            memory::make_room(cx);
        }
    }

    /// Show what was read, where the reader was if it is as large as what was there.
    pub fn take(&mut self, read: Result<Read, Refusal>, cx: &mut Context<Self>) {
        match read {
            Ok(Read {
                picture,
                file_bytes,
            }) => {
                self.let_go(cx);
                if self.size != Some(picture.size) {
                    self.placement = Placement::default();
                    self.drag = None;
                }
                self.size = Some(picture.size);
                self.file_bytes = file_bytes;
                self.picture = Some(Rc::new(picture));
                self.refusal = None;
                (self.frame, self.next) = (0, None);
                self.show_controls(cx);
                memory::make_room(cx);
            }
            Err(refusal) => self.refusal = Some(refusal),
        }
        cx.notify();
    }

    /// What the status line says about it.
    pub fn status(&self) -> Vec<String> {
        let Some(size) = self.size else {
            return Vec::new();
        };
        let mut items = Vec::new();
        if self.refusal.is_some() {
            items.push("変更後の画像を読めないため、前の内容を表示中".to_string());
        }
        if self.picture.as_ref().is_some_and(|picture| picture.cut) {
            items.push("先頭フレームのみ表示".to_string());
        }
        items.push(status::size_label(size));
        if self.area().width > 0.0 {
            items.push(status::zoom_label(self.shown(size).zoom));
        }
        items.push(status::bytes_label(self.file_bytes));
        items
    }

    /// Go on to the next frame of a moving picture in time. It rests while its window does,
    /// as in Markdown, and while its tab is hidden, as it is not drawn then.
    fn play(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(picture) = &self.picture else { return };
        let count = picture.delays.len();
        if count < 2 || self.next.is_some() || !window.is_window_active() || cx.reduce_motion() {
            return;
        }
        let delay = picture.delays[self.frame % count];
        self.next = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            let _ = this.update(cx, |this, cx| {
                this.next = None;
                this.frame = (this.frame + 1) % count;
                cx.notify();
            });
        }));
    }

    /// The room for it, in pixels of the screen.
    fn area(&self) -> Area {
        Area {
            width: f64::from(f32::from(self.bounds.size.width) * self.scale),
            height: f64::from(f32::from(self.bounds.size.height) * self.scale),
        }
    }

    fn shown(&self, size: Size) -> Shown {
        self.placement.shown(size, self.area())
    }

    /// A distance in the window, in pixels of the screen.
    fn on_the_screen(&self, distance: Point<Pixels>) -> placement::Point {
        placement::Point {
            x: f64::from(f32::from(distance.x) * self.scale),
            y: f64::from(f32::from(distance.y) * self.scale),
        }
    }

    fn place(
        &mut self,
        cx: &mut Context<Self>,
        place: impl FnOnce(Placement, Size, Area) -> Placement,
    ) {
        if let Some(size) = self.size {
            self.placement = place(self.placement, size, self.area());
            cx.notify();
        }
    }

    pub fn zoom_step(&mut self, larger: bool, cx: &mut Context<Self>) {
        self.place(cx, |at, size, area| at.stepped(larger, size, area));
    }

    pub fn zoom_to_fit(&mut self, cx: &mut Context<Self>) {
        self.place(cx, |_, _, _| Placement::default());
    }

    pub fn own_size(&mut self, cx: &mut Context<Self>) {
        self.place(cx, |at, size, area| at.own_size(size, area));
    }

    fn zoom_at(&mut self, times: f32, position: Point<Pixels>, cx: &mut Context<Self>) {
        let at = self.on_the_screen(position - self.bounds.origin);
        self.place(cx, |old, size, area| {
            let zoom = old.shown(size, area).zoom * f64::from(times);
            old.zoomed(zoom, at, size, area)
        });
    }

    fn move_by(&mut self, distance: Point<Pixels>, cx: &mut Context<Self>) {
        let by = self.on_the_screen(distance);
        self.place(cx, |at, size, area| at.moved(by, size, area));
    }

    /// A key that moves the picture, as in a browser. Whether it was one.
    pub fn move_with_key(&mut self, keystroke: &Keystroke, cx: &mut Context<Self>) -> bool {
        let held = keystroke.modifiers;
        if held.control || held.alt || held.platform {
            return false;
        }
        let line = px(LINE);
        let page = (self.bounds.size.height - line).max(line);
        let all = px(1e7);
        let (x, y) = match keystroke.key.as_str() {
            "left" => (line, px(0.)),
            "right" => (-line, px(0.)),
            "up" => (px(0.), line),
            "down" => (px(0.), -line),
            "pageup" => (px(0.), page),
            "space" if held.shift => (px(0.), page),
            "pagedown" | "space" => (px(0.), -page),
            "home" => (px(0.), all),
            "end" => (px(0.), -all),
            _ => return false,
        };
        self.move_by(point(x, y), cx);
        true
    }

    fn on_wheel(&mut self, event: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let delta = event.delta.pixel_delta(px(LINE));
        if event.modifiers.control || event.modifiers.platform {
            let times = (f32::from(delta.y) / WHEEL).exp();
            self.zoom_at(times, event.position, cx);
        } else if event.modifiers.shift && delta.x == px(0.) {
            self.move_by(point(delta.y, px(0.)), cx);
        } else {
            self.move_by(delta, cx);
        }
    }

    fn on_drag(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.show_controls(cx);
        let Some(from) = self.drag else {
            return;
        };
        // Let go of outside the window, which is not told.
        if event.pressed_button != Some(MouseButton::Left) {
            self.drag = None;
            cx.notify();
            return;
        }
        self.drag = Some(event.position);
        self.move_by(event.position - from, cx);
    }

    /// Whether some of it is outside the window.
    fn can_move(&self) -> bool {
        self.size.is_some_and(|size| {
            let (shown, area) = (self.shown(size), self.area());
            // Rounding makes no difference.
            shown.width > area.width + 0.5 || shown.height > area.height + 0.5
        })
    }

    /// It is about to be drawn there.
    fn laid_out(&mut self, bounds: Bounds<Pixels>, scale: f32, cx: &mut Context<Self>) {
        if self.bounds != bounds || self.scale != scale {
            self.bounds = bounds;
            self.scale = scale;
            // The status line, which tells the zoom, was drawn for the old one. Nothing can be
            // asked to be drawn again while the window is.
            let view = cx.entity_id();
            cx.defer(move |cx| cx.notify(view));
        }
    }
}

impl memory::Keeper for PictureView {
    fn held(&self) -> Vec<memory::Held> {
        vec![memory::Held {
            bytes: self.picture.as_ref().map_or(0, |picture| picture.bytes),
            on_screen: self.shown_by.is_some(),
            looked_at: self.looked_at,
        }]
    }

    fn let_go(&mut self, _: &[usize], cx: &mut App) {
        self.let_go(cx);
    }
}

impl Render for PictureView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.play(window, cx);
        let refused = (self.picture.is_none())
            .then_some(self.refusal.as_ref())
            .flatten();
        let cursor = match (self.can_move(), self.drag) {
            (false, _) => CursorStyle::Arrow,
            (true, None) => CursorStyle::OpenHand,
            (true, Some(_)) => CursorStyle::ClosedHand,
        };
        let (view, painted) = (cx.entity(), cx.entity());
        div()
            .id("picture")
            .role(Role::Image)
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(cx.theme().muted)
            .cursor(cursor)
            .on_scroll(cx.listener(Self::on_wheel))
            .on_pinch(cx.listener(|this, event: &PinchEvent, _, cx| {
                this.zoom_at(1. + event.delta, event.position, cx);
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    this.drag = Some(event.position);
                    cx.notify();
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.drag = None;
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(Self::on_drag))
            .child(
                canvas(
                    move |bounds, window, cx| {
                        let scale = window.scale_factor();
                        view.update(cx, |view, cx| view.laid_out(bounds, scale, cx));
                    },
                    move |bounds, _, window, cx| painted.read(cx).paint(bounds, window),
                )
                .absolute()
                .size_full(),
            )
            .children(self.controls(cx))
            .when_some(refused, |this, refusal| {
                this.child(
                    div()
                        .absolute()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_color(cx.theme().muted_foreground)
                        .child(refusal.told()),
                )
            })
    }
}
