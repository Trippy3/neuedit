//! Where a picture is in the window, and how large: fitted, zoomed and moved.
//!
//! Lengths are in pixels of the screen, so at 1.0 each pixel of the picture is one of the
//! screen, and nothing is blurred.

use crate::picture::Size;

/// The largest zoom, at which single pixels can be told apart.
const MOST: f64 = 32.0;
/// The smallest zoom, unless the picture has to be smaller to fit.
const LEAST: f64 = 0.05;
/// One step of zooming with the keyboard.
const STEP: f64 = 1.25;
/// A picture higher than this many times its width is read from its top, like a page: all
/// of it at once would be a thin strip. (A phone's screen is a little over twice.)
const PAGE: f64 = 4.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

/// The part of the window that shows the picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    pub width: f64,
    pub height: f64,
}

/// Where the picture is, from the area's top left corner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shown {
    pub zoom: f64,
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub height: f64,
}

/// What the reader chose. The default fits the picture into the window, whatever size
/// that comes to have.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Placement {
    /// `None` fits.
    zoom: Option<f64>,
    /// The picture's top left corner. `None`: at the top, and in the middle.
    corner: Option<Point>,
}

impl Placement {
    pub fn fits(self) -> bool {
        self.zoom.is_none()
    }

    pub fn shown(self, picture: Size, area: Area) -> Shown {
        let zoom = self.zoom.unwrap_or_else(|| fit(picture, area));
        let width = f64::from(picture.width) * zoom;
        let height = f64::from(picture.height) * zoom;
        let corner = self.corner.unwrap_or(Point { x: 0.0, y: 0.0 });
        let middle = self.corner.is_none().then_some((area.width - width) / 2.0);
        Shown {
            zoom,
            left: held(middle.unwrap_or(corner.x), width, area.width),
            top: held(corner.y, height, area.height),
            width,
            height,
        }
    }

    /// Moved by this much, but never past the picture's edge.
    pub fn moved(self, by: Point, picture: Size, area: Area) -> Self {
        let shown = self.shown(picture, area);
        let corner = Point {
            x: held(shown.left + by.x, shown.width, area.width),
            y: held(shown.top + by.y, shown.height, area.height),
        };
        Self {
            corner: Some(corner),
            ..self
        }
    }

    /// At `zoom`, with the spot of the picture under `at` staying there.
    pub fn zoomed(self, zoom: f64, at: Point, picture: Size, area: Area) -> Self {
        let old = self.shown(picture, area);
        let zoom = zoom.clamp(LEAST.min(fit(picture, area)), MOST);
        let grown = zoom / old.zoom;
        Self {
            zoom: Some(zoom),
            corner: Some(Point {
                x: at.x - (at.x - old.left) * grown,
                y: at.y - (at.y - old.top) * grown,
            }),
        }
    }

    /// One step larger or smaller around the middle, stopping at the picture's own size.
    pub fn stepped(self, larger: bool, picture: Size, area: Area) -> Self {
        let old = self.shown(picture, area).zoom;
        let new = if larger { old * STEP } else { old / STEP };
        let passes = (old < 1.0 && new > 1.0) || (old > 1.0 && new < 1.0);
        self.zoomed(if passes { 1.0 } else { new }, middle(area), picture, area)
    }

    /// Each pixel of the picture on one of the screen.
    pub fn own_size(self, picture: Size, area: Area) -> Self {
        self.zoomed(1.0, middle(area), picture, area)
    }
}

fn middle(area: Area) -> Point {
    Point {
        x: area.width / 2.0,
        y: area.height / 2.0,
    }
}

/// The zoom at which the picture fits. Small ones are not enlarged.
fn fit(picture: Size, area: Area) -> f64 {
    let (width, height) = (f64::from(picture.width), f64::from(picture.height));
    let across = area.width / width;
    let down = area.height / height;
    let fit = if height > width * PAGE {
        across
    } else {
        across.min(down)
    };
    // The area is empty before the window is laid out.
    fit.clamp(f64::MIN_POSITIVE, 1.0)
}

/// Where an edge of the picture may be: in the middle if there is room, or else so that no
/// room is left empty.
fn held(edge: f64, length: f64, room: f64) -> f64 {
    if length <= room {
        (room - length) / 2.0
    } else {
        edge.clamp(room - length, 0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Area = Area {
        width: 1000.0,
        height: 800.0,
    };
    const PHOTO: Size = Size {
        width: 4000,
        height: 2000,
    };

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    /// The spot of the picture under `at`.
    fn under(at: Point, shown: Shown) -> (f64, f64) {
        (
            (at.x - shown.left) / shown.zoom,
            (at.y - shown.top) / shown.zoom,
        )
    }

    #[test]
    fn a_picture_opens_whole_and_in_the_middle() {
        let shown = Placement::default().shown(PHOTO, AREA);
        assert_eq!((shown.zoom, shown.left, shown.top), (0.25, 0.0, 150.0));
        let icon = Size {
            width: 100,
            height: 100,
        };
        let shown = Placement::default().shown(icon, AREA);
        assert_eq!((shown.zoom, shown.left, shown.top), (1.0, 450.0, 350.0));
    }

    #[test]
    fn a_very_high_picture_opens_at_its_top_and_as_wide_as_the_window() {
        let page = Size {
            width: 2000,
            height: 20000,
        };
        let shown = Placement::default().shown(page, AREA);
        assert_eq!((shown.zoom, shown.left, shown.top), (0.5, 0.0, 0.0));
        let phone = Size {
            width: 1080,
            height: 2400,
        };
        let shown = Placement::default().shown(phone, AREA);
        assert!(near(shown.height, AREA.height));
    }

    #[test]
    fn it_follows_the_window_until_it_is_zoomed() {
        let narrow = Area {
            width: 400.0,
            ..AREA
        };
        assert_eq!(Placement::default().shown(PHOTO, narrow).zoom, 0.1);
        let own = Placement::default().own_size(PHOTO, AREA);
        assert!(!own.fits());
        assert_eq!(own.shown(PHOTO, narrow).zoom, 1.0);
    }

    #[test]
    fn zooming_keeps_what_is_under_the_pointer() {
        let at = Point { x: 700.0, y: 380.0 };
        let mut placement = Placement::default();
        for zoom in [0.8, 3.0, 1.5] {
            let before = under(at, placement.shown(PHOTO, AREA));
            placement = placement.zoomed(zoom, at, PHOTO, AREA);
            let after = under(at, placement.shown(PHOTO, AREA));
            assert!(near(before.0, after.0) && near(before.1, after.1), "{zoom}");
        }
    }

    #[test]
    fn it_never_leaves_the_window() {
        let own = Placement::default().own_size(PHOTO, AREA);
        for (by, corner) in [(1e6, (0.0, 0.0)), (-1e6, (-3000.0, -1200.0))] {
            let shown = own
                .moved(Point { x: by, y: by }, PHOTO, AREA)
                .shown(PHOTO, AREA);
            assert_eq!((shown.left, shown.top), corner);
        }
        // Moving past the edge is not saved up: it comes back at once.
        let past = own.moved(Point { x: 1e6, y: 0.0 }, PHOTO, AREA);
        let back = past.moved(Point { x: -10.0, y: 0.0 }, PHOTO, AREA);
        assert_eq!(back.shown(PHOTO, AREA).left, -10.0);
        // There is nowhere to move while all of it is seen.
        let still = Placement::default().moved(Point { x: 9.0, y: 9.0 }, PHOTO, AREA);
        assert_eq!(
            still.shown(PHOTO, AREA),
            Placement::default().shown(PHOTO, AREA)
        );
    }

    #[test]
    fn steps_stop_at_the_pictures_own_size_and_at_the_limits() {
        let near_own = Placement::default().zoomed(0.9, middle(AREA), PHOTO, AREA);
        let own = near_own.stepped(true, PHOTO, AREA);
        assert_eq!(own.shown(PHOTO, AREA).zoom, 1.0);
        assert_eq!(own.stepped(true, PHOTO, AREA).shown(PHOTO, AREA).zoom, STEP);
        for (larger, limit) in [(true, MOST), (false, LEAST)] {
            let end = (0..99).fold(own, |at, _| at.stepped(larger, PHOTO, AREA));
            assert_eq!(end.shown(PHOTO, AREA).zoom, limit);
        }
    }

    #[test]
    fn a_window_without_any_room_is_no_trouble() {
        let none = Area {
            width: 0.0,
            height: 0.0,
        };
        let placement = Placement::default().stepped(true, PHOTO, none);
        let shown = placement.shown(PHOTO, none);
        assert!(shown.zoom.is_finite() && shown.left.is_finite() && shown.top.is_finite());
    }
}
