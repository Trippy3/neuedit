//! Drawing a picture: the parts of it on the screen, from the level that is just large enough.

use gpui_kit::*;

use super::PictureView;
use super::tiles::{Part, Unpacked};

/// The squares behind what can be seen through.
const SQUARE: Pixels = px(10.);
const SQUARES: (u32, u32) = (0xffffff, 0xd8d8d8);

impl PictureView {
    pub(super) fn paint(&self, area: Bounds<Pixels>, window: &mut Window) {
        let (Some(picture), Some(size)) = (&self.picture, self.size) else {
            return;
        };
        let shown = self.shown(size);
        let scale = f64::from(window.scale_factor());
        let length = |pixels: f64| px((pixels / scale) as f32);
        // On whole pixels of the screen, or each would be a blend of two.
        let corner = point(length(shown.left.round()), length(shown.top.round()));
        let whole = Bounds::new(
            area.origin + corner,
            gpui_kit::size(length(shown.width), length(shown.height)),
        );
        let mask = ContentMask {
            bounds: whole.intersect(&area),
        };
        window.with_content_mask(Some(mask), |window| {
            if picture.see_through {
                paint_squares(whole, area, window);
            }
            paint_tiles(picture, self.frame, shown.zoom, whole, area, window);
        });
    }
}

/// The squares are the picture's: they move with it.
fn paint_squares(whole: Bounds<Pixels>, area: Bounds<Pixels>, window: &mut Window) {
    let seen = whole.intersect(&area);
    window.paint_quad(fill(seen, rgb(SQUARES.0)));
    let first = |from: Pixels, to: Pixels| ((to - from) / SQUARE).floor() as i64;
    let last = |from: Pixels, to: Pixels| ((to - from) / SQUARE).ceil() as i64;
    for row in first(whole.top(), seen.top())..last(whole.top(), seen.bottom()) {
        for column in first(whole.left(), seen.left())..last(whole.left(), seen.right()) {
            if (row + column) % 2 != 0 {
                let corner = whole.origin + point(SQUARE * column as f32, SQUARE * row as f32);
                let square = Bounds::new(corner, gpui_kit::size(SQUARE, SQUARE));
                window.paint_quad(fill(square, rgb(SQUARES.1)));
            }
        }
    }
}

fn paint_tiles(
    picture: &Unpacked,
    frame: usize,
    zoom: f64,
    whole: Bounds<Pixels>,
    area: Bounds<Pixels>,
    window: &mut Window,
) {
    // The smallest that is not enlarged.
    let needed = f64::from(picture.size.width) * zoom;
    let mut levels = picture.levels.iter().rev();
    let level = levels.find(|level| f64::from(level.width) + 0.5 >= needed);
    let Some(level) = level.or(picture.levels.first()) else {
        return;
    };
    let across = whole.size.width / level.width as f32;
    let down = whole.size.height / level.height as f32;
    let at = |x: u32, y: u32| whole.origin + point(across * x as f32, down * y as f32);
    for tile in &level.tiles {
        let (inner, outer) = bounds_of(&tile.part, at);
        if !inner.intersects(&area) {
            continue;
        }
        let corners = Corners::default();
        let drawn = window.paint_image(inner, outer, corners, tile.pixels.clone(), frame, false);
        if let Err(error) = drawn {
            eprintln!("a part of the picture is not drawn: {error:#}");
        }
    }
}

/// Where a tile is seen, and where all of its pixels would be, the border too.
fn bounds_of(
    tile: &Part,
    at: impl Fn(u32, u32) -> Point<Pixels>,
) -> (Bounds<Pixels>, Bounds<Pixels>) {
    let (left, top) = tile.outer;
    let (width, height) = tile.outer_size;
    (
        Bounds::from_corners(
            at(tile.left, tile.top),
            at(tile.left + tile.width, tile.top + tile.height),
        ),
        Bounds::from_corners(at(left, top), at(left + width, top + height)),
    )
}
