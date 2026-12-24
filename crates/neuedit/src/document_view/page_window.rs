//! Showing and hiding an HTML page without a flicker.
//!
//! On X11 the page is a window of its own over the document. Taking such a window off the
//! screen and putting it back shows, for some 50 ms, the desktop behind (the window starts
//! out transparent), then black (WebKitGTK paints anew), then the page. So a page not to be
//! seen is put aside instead: moved, still painted, to beside the document's window, which
//! clips it. Back in place, it is there at once.
//!
//! A page put aside goes on running its scripts and animations, so one not returned to
//! soon is taken off the screen after all. That one, and a new page, are first shown
//! aside, and put in place once loaded and painted.
//!
//! Elsewhere hiding a page costs nothing, and it is only hidden.

use std::time::{Duration, Instant};

use gpui_kit::*;
use wry::dpi::{PhysicalPosition, PhysicalSize};

use super::DocumentView;
use crate::linux;

const HAS_OWN_WINDOW: bool = cfg!(target_os = "linux");
/// How long a page is kept painted after it was last seen.
const KEPT_PAINTED: Duration = Duration::from_secs(30);
/// How long WebKitGTK takes to paint a page put back on the screen.
const PAINTING: Duration = Duration::from_millis(100);
/// How long it takes from having loaded a page, already on the screen, to painting it.
const PAINTING_LOADED: Duration = Duration::from_millis(50);
/// The longest to wait for a page to load: then it is shown loading, as in a browser.
const LOADING: Duration = Duration::from_millis(800);
const POLL: Duration = Duration::from_millis(10);

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Place {
    /// Off the screen, as a new page.
    #[default]
    Off,
    /// Painted beside the window.
    Aside,
    /// Beside the window until it is painted, then in place.
    Coming,
    /// In the document.
    Shown,
}

/// Where the page's window is.
#[derive(Default)]
pub(super) struct PageWindow {
    place: Place,
    /// What is to change `place` after a while. Replaced or dropped, it does not.
    waiting: Option<Task<()>>,
    /// The document's content on the window, in device pixels, for the page aside to have
    /// the size it is to be shown in.
    area: Bounds<DevicePixels>,
}

impl PageWindow {
    /// Be at `place` until something else happens.
    fn stay(&mut self, place: Place) {
        self.place = place;
        self.waiting = None;
    }

    /// Be at `place` until `next` has waited and changes it.
    fn stay_until(&mut self, place: Place, next: Task<()>) {
        self.place = place;
        self.waiting = Some(next);
    }

    /// Whether the document is to draw the page, which puts it in place.
    pub(super) fn in_place(&self) -> bool {
        self.place == Place::Shown
    }
}

impl DocumentView {
    /// Show the page, or hide it. With `loads`, the page is loading: it is to have loaded
    /// more often than that before it is seen.
    pub(super) fn show_page(
        &mut self,
        visible: bool,
        loads: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        let Some(webview) = self.webview.clone() else {
            return;
        };
        if !HAS_OWN_WINDOW {
            self.page_window
                .stay(if visible { Place::Shown } else { Place::Off });
            webview.update(cx, |webview, _| {
                if visible {
                    webview.show();
                } else {
                    webview.hide();
                }
            });
            return;
        }
        let place = self.page_window.place;
        match (visible, place) {
            (true, Place::Aside) if loads.is_none() => {
                self.page_window.stay(Place::Shown);
            }
            (true, Place::Off | Place::Aside) => {
                webview.update(cx, |webview, _| webview.show());
                self.put_aside(cx);
                let shown = Self::bring_when_painted(loads, cx);
                self.page_window.stay_until(Place::Coming, shown);
            }
            (true, Place::Coming | Place::Shown) => {}
            (false, Place::Coming | Place::Shown) => {
                if let Some(host) = self.host {
                    linux::give_back_keyboard(webview.read(cx).raw(), host);
                }
                self.put_aside(cx);
                let off = Self::take_off_later(cx);
                self.page_window.stay_until(Place::Aside, off);
            }
            (false, Place::Off) => webview.update(cx, |webview, _| webview.hide()),
            (false, Place::Aside) => {}
        }
        cx.notify();
    }

    fn bring_when_painted(loads: Option<usize>, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            let started = Instant::now();
            while let Some(loads) = loads
                && started.elapsed() < LOADING
                && let Ok(loading) = this.read_with(cx, |this, _| this.page_loads() <= loads)
                && loading
            {
                cx.background_executor().timer(POLL).await;
            }
            let painted = (started + PAINTING).max(Instant::now() + PAINTING_LOADED);
            cx.background_executor()
                .timer(painted.saturating_duration_since(Instant::now()))
                .await;
            let _ = this.update(cx, |this, cx| {
                this.page_window.place = Place::Shown;
                cx.notify();
            });
        })
    }

    fn take_off_later(cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(kept_painted()).await;
            let _ = this.update(cx, |this, cx| {
                this.page_window.place = Place::Off;
                if let Some(webview) = &this.webview {
                    webview.update(cx, |webview, _| webview.hide());
                }
            });
        })
    }

    /// The document's content was laid out at `area`.
    pub(super) fn page_area(&mut self, area: Bounds<Pixels>, scale: f32, cx: &mut Context<Self>) {
        let area = area.to_device_pixels(scale);
        if self.page_window.area == area {
            return;
        }
        self.page_window.area = area;
        if HAS_OWN_WINDOW && matches!(self.page_window.place, Place::Aside | Place::Coming) {
            self.put_aside(cx);
        }
    }

    /// Move the page out of the window, to its left.
    fn put_aside(&self, cx: &App) {
        let (Some(webview), size) = (&self.webview, self.page_window.area.size) else {
            return;
        };
        if size.width.0 <= 0 || size.height.0 <= 0 {
            return;
        }
        let bounds = wry::Rect {
            position: PhysicalPosition::new(-size.width.0, 0).into(),
            size: PhysicalSize::new(size.width.0, size.height.0).into(),
        };
        if let Err(error) = webview.read(cx).set_bounds(bounds) {
            eprintln!("cannot move the page aside: {error}");
        }
    }
}

/// [`KEPT_PAINTED`], or for tests `NE_TEST_PAGE_KEPT_MS`.
fn kept_painted() -> Duration {
    std::env::var("NE_TEST_PAGE_KEPT_MS")
        .ok()
        .and_then(|millis| millis.parse().ok())
        .map_or(KEPT_PAINTED, Duration::from_millis)
}
