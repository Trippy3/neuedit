//! How much memory and time drawing an SVG takes, estimated before it is drawn.
//!
//! It goes through the SVG as resvg does. A group with an opacity, a mask or a filter is
//! drawn on a layer of its own, which may be 25 times as large as the picture, and a filter
//! can take seconds for each: a file of 200 bytes can ask for gigabytes.

use anyhow::ensure;
use ne_core::picture::Refusal;
use usvg::filter::{Filter, Kind};
use usvg::{Group, Image, ImageKind, Node, Paint, Path, Transform, Tree};

/// The most memory for the picture and its layers.
const MOST_BYTES: f64 = 512.0 * 1024.0 * 1024.0;
/// The most time for all of it, in nanoseconds by the measured costs below.
const MOST_WORK: f64 = 4e9;

/// Nanoseconds for a pixel, measured with resvg 0.49 and rounded up.
const LAYER: f64 = 6.0;
const FILL: f64 = 2.0;
const GRADIENT: f64 = 6.0;
const PICTURE: f64 = 15.0;
/// Nanoseconds for a piece of a line, and for a dash.
const PIECE: f64 = 60.0;
const DASH: f64 = 200.0;
/// The side of the largest layer resvg makes, in sides of the picture.
const LAYER_SIDES: f64 = 5.0;

struct Meter {
    /// The most pixels a layer has.
    most_layer: f64,
    work: f64,
}

/// An error if drawing `tree` with `scale`, on `pixels` pixels, takes too much.
pub fn ensure_bounded(tree: &Tree, scale: f32, pixels: f64) -> anyhow::Result<()> {
    let mut meter = Meter {
        most_layer: pixels * LAYER_SIDES * LAYER_SIDES,
        work: 0.0,
    };
    let canvas = Canvas {
        pixels,
        held: pixels,
    };
    meter.nodes(tree.root(), Transform::from_scale(scale, scale), canvas)
}

/// What is drawn on.
#[derive(Clone, Copy)]
struct Canvas {
    pixels: f64,
    /// With all the layers below it, which are kept meanwhile.
    held: f64,
}

impl Meter {
    /// A layer of `pixels` more, over `canvas`.
    fn layer(&mut self, canvas: Canvas, pixels: f64) -> anyhow::Result<Canvas> {
        let layer = Canvas {
            pixels,
            held: canvas.held + pixels,
        };
        ensure!(
            layer.held * 4.0 <= MOST_BYTES,
            Refusal::TooLarge("it takes too much memory".into())
        );
        self.work(pixels * LAYER)?;
        Ok(layer)
    }

    fn work(&mut self, nanoseconds: f64) -> anyhow::Result<()> {
        self.work += nanoseconds;
        // Also false if a size was not a number.
        ensure!(
            self.work <= MOST_WORK,
            Refusal::TooLarge("it takes too long to draw".into())
        );
        Ok(())
    }

    fn nodes(&mut self, group: &Group, at: Transform, canvas: Canvas) -> anyhow::Result<()> {
        for node in group.children() {
            match node {
                Node::Group(group) => self.group(group, at, canvas)?,
                Node::Path(path) => self.path(path, at, canvas)?,
                Node::Image(image) => self.image(image, at, canvas)?,
                Node::Text(text) => self.group(text.flattened(), at, canvas)?,
            }
        }
        Ok(())
    }

    fn group(&mut self, group: &Group, at: Transform, canvas: Canvas) -> anyhow::Result<()> {
        let at = at.pre_concat(group.transform());
        if !group.should_isolate() {
            return self.nodes(group, at, canvas);
        }
        let bounds = group.layer_bounding_box();
        // Two pixels are added at each side.
        let pixels = area(bounds.width(), bounds.height(), at, 4.0).min(self.most_layer);
        let layer = self.layer(canvas, pixels)?;
        self.nodes(group, at, layer)?;
        for filter in group.filters() {
            self.filter(filter, at, layer)?;
        }
        let mut clip = group.clip_path();
        while let Some(path) = clip {
            let over = self.layer(layer, pixels)?;
            self.nodes(path.root(), at.pre_concat(path.transform()), over)?;
            clip = path.clip_path();
        }
        let mut mask = group.mask();
        while let Some(path) = mask {
            let over = self.layer(layer, pixels)?;
            self.nodes(path.root(), at, over)?;
            mask = path.mask();
        }
        Ok(())
    }

    fn filter(&mut self, filter: &Filter, at: Transform, canvas: Canvas) -> anyhow::Result<()> {
        let mut held = canvas;
        for primitive in filter.primitives() {
            // The result of each is kept for those after it.
            held = Canvas {
                pixels: canvas.pixels,
                ..self.layer(held, canvas.pixels)?
            };
            self.work(canvas.pixels * filter_cost(primitive.kind(), at, canvas.pixels))?;
            if let Kind::Image(image) = primitive.kind() {
                self.nodes(image.root(), at, held)?;
            }
        }
        Ok(())
    }

    fn path(&mut self, path: &Path, at: Transform, canvas: Canvas) -> anyhow::Result<()> {
        let bounds = path.stroke_bounding_box();
        let pixels = area(bounds.width(), bounds.height(), at, 2.0).min(canvas.pixels);
        let pieces = path.data().len() as f64;
        for paint in [
            path.fill().map(|fill| fill.paint()),
            path.stroke().map(|stroke| stroke.paint()),
        ]
        .into_iter()
        .flatten()
        {
            let fill = match paint {
                Paint::LinearGradient(_) | Paint::RadialGradient(_) => GRADIENT,
                Paint::Color(_) | Paint::Pattern(_) => FILL,
            };
            self.work(pixels * fill + pieces * PIECE)?;
            if let Paint::Pattern(pattern) = paint {
                let (x, y) = at.pre_concat(pattern.transform()).get_scale();
                let rect = pattern.rect();
                let scaled = Transform::from_scale(x, y);
                let tile = area(rect.width(), rect.height(), scaled, 1.0);
                let layer = self.layer(canvas, tile)?;
                self.nodes(pattern.root(), scaled, layer)?;
            }
        }
        if let Some(dashes) = path.stroke().and_then(|stroke| stroke.dasharray()) {
            let round: f64 = dashes.iter().copied().map(f64::from).sum();
            let count = length(path) / round * dashes.len() as f64;
            // Over a million dashes, tiny-skia draws the line without them.
            self.work(count.min(1e6) * DASH)?;
        }
        Ok(())
    }

    fn image(&mut self, image: &Image, at: Transform, canvas: Canvas) -> anyhow::Result<()> {
        match image.kind() {
            ImageKind::SVG(tree) => {
                let layer = self.layer(canvas, canvas.pixels)?;
                self.nodes(tree.root(), at, layer)
            }
            _ => {
                let pixels = f64::from(image.size().width()) * f64::from(image.size().height());
                self.layer(canvas, pixels)?;
                self.work(pixels * PICTURE + canvas.pixels * FILL)
            }
        }
    }
}

/// The pixels of a box this large, drawn at `at`, with `more` at each side together.
fn area(width: f32, height: f32, at: Transform, more: f64) -> f64 {
    let [width, height] = [width, height].map(f64::from);
    let [sx, kx, ky, sy] = [at.sx, at.kx, at.ky, at.sy].map(|value| f64::from(value).abs());
    (width * sx + height * kx + more) * (width * ky + height * sy + more)
}

/// About as long as the line of `path`: from point to point.
fn length(path: &Path) -> f64 {
    let points = path.data().points();
    points
        .windows(2)
        .map(|pair| f64::from((pair[1].x - pair[0].x).hypot(pair[1].y - pair[0].y)))
        .sum()
}

/// Nanoseconds for a pixel, measured with resvg 0.49 and rounded up.
fn filter_cost(kind: &Kind, at: Transform, pixels: f64) -> f64 {
    match kind {
        Kind::GaussianBlur(_) => 90.0,
        Kind::DropShadow(_) => 120.0,
        Kind::DiffuseLighting(_) | Kind::SpecularLighting(_) | Kind::DisplacementMap(_) => 40.0,
        Kind::Turbulence(turbulence) => 50.0 + 50.0 * f64::from(turbulence.num_octaves()),
        Kind::ConvolveMatrix(matrix) => {
            15.0 + 3.0 * f64::from(matrix.matrix().columns()) * f64::from(matrix.matrix().rows())
        }
        Kind::Morphology(morphology) => {
            // It looks at every pixel within the radius, for each.
            let (x, y) = at.get_scale();
            let columns = (f64::from(morphology.radius_x().get() * x) * 2.0).max(1.0);
            let rows = (f64::from(morphology.radius_y().get() * y) * 2.0).max(1.0);
            15.0 + (columns * rows).min(pixels)
        }
        _ => 15.0,
    }
}
