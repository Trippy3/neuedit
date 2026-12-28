//! Pictures in a document, checked before GPUI draws them.
//!
//! GPUI's own loader draws an SVG with whatever it names, any file of the user's
//! included, and with as much memory as it asks for. So no path of a document reaches that
//! loader: a picture is read and checked here, and GPUI gets the bytes that passed.

mod cost;
mod expand;
mod raster;
mod svg;

use std::hash::{DefaultHasher, Hash, Hasher};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context as _, anyhow, ensure};
use futures::lock::{Mutex, MutexGuard};
use gpui_kit::{App, Asset, ImageCacheError, ImageSource, RenderImage, SvgRenderer};
use ne_core::{disk, told};

/// The largest file read as a picture, and the most an SVG may hold once unpacked.
const MOST_FILE_BYTES: u64 = 64 * 1024 * 1024;
/// The most pixels of a picture, also of one inside an SVG.
const MOST_PIXELS: u64 = 64_000_000;
/// Files and pictures over these are taken one at a time, whichever document they are in.
const LARGE_FILE_BYTES: u64 = 8 * 1024 * 1024;
const LARGE_PIXELS: u64 = 4_000_000;

/// The picture in the file `path`.
pub fn file(path: PathBuf) -> ImageSource {
    source(Picture::File(path.into()))
}

fn source(picture: Picture) -> ImageSource {
    ImageSource::Custom(Arc::new(move |window, cx| {
        window.use_asset::<Loader>(&picture, cx)
    }))
}

#[derive(Clone, Hash)]
enum Picture {
    File(Arc<Path>),
    Drawing(Drawing),
}

/// An SVG made from what is written in a document.
#[derive(Clone)]
pub struct Drawing {
    /// Told apart by this, as it is looked up on every frame.
    id: u64,
    svg: Arc<str>,
}

impl Drawing {
    pub fn new(svg: String) -> Self {
        let mut hasher = DefaultHasher::new();
        svg.hash(&mut hasher);
        Self {
            id: hasher.finish(),
            svg: svg.into(),
        }
    }
}

impl From<Drawing> for ImageSource {
    fn from(drawing: Drawing) -> Self {
        source(Picture::Drawing(drawing))
    }
}

impl Hash for Drawing {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.id.hash(state);
    }
}

enum Loader {}

impl Asset for Loader {
    type Source = Picture;
    type Output = Result<Arc<RenderImage>, ImageCacheError>;

    fn load(picture: Picture, cx: &mut App) -> impl Future<Output = Self::Output> + Send + 'static {
        let renderer = cx.svg_renderer();
        async move {
            let loaded = match &picture {
                Picture::File(path) => load_file(path, renderer).await,
                Picture::Drawing(drawing) => {
                    let _turn = turn().await;
                    guarded(|| draw(drawing.svg.as_bytes(), &renderer))
                }
            };
            loaded.map_err(|error| {
                let name = match &picture {
                    Picture::File(path) => path.display().to_string(),
                    Picture::Drawing(_) => "a drawing".into(),
                };
                let told = format!("picture not shown: {name}: {error:#}");
                eprintln!("{}", told::line(&told));
                ImageCacheError::Other(Arc::new(error))
            })
        }
    }
}

/// Waits for the turn of a picture that takes much memory.
async fn turn() -> MutexGuard<'static, ()> {
    static TURN: Mutex<()> = Mutex::new(());
    TURN.lock().await
}

async fn load_file(path: &Path, renderer: SvgRenderer) -> anyhow::Result<Arc<RenderImage>> {
    let mut held = None;
    // How large it is only decides about the turn: reading it checks again.
    if std::fs::metadata(path).is_ok_and(|file| file.len() > LARGE_FILE_BYTES) {
        held = Some(turn().await);
    }
    let bytes =
        disk::read_at_most(path, MOST_FILE_BYTES).map_err(|error| anyhow!(disk::why(&error)))?;
    let raster = raster::look(&bytes)?;
    let large = raster.is_none_or(|raster| raster.pixels() > LARGE_PIXELS);
    if large && held.is_none() {
        held = Some(turn().await);
    }
    let drawn = guarded(|| match raster {
        Some(raster) => raster::decode(bytes, raster, renderer),
        None => draw(&bytes, &renderer),
    });
    drop(held);
    drawn
}

/// The SVG in `bytes`, drawn as GPUI draws one, without what the checks take out.
fn draw(bytes: &[u8], renderer: &SvgRenderer) -> anyhow::Result<Arc<RenderImage>> {
    let checked = svg::check(bytes)?;
    renderer
        .render_single_frame(checked.text.as_bytes(), checked.scale)
        .context("drawing it")
}

/// What `work` gives, or an error if a library panics over a broken picture.
fn guarded<T>(work: impl FnOnce() -> anyhow::Result<T>) -> anyhow::Result<T> {
    catch_unwind(AssertUnwindSafe(work)).unwrap_or_else(|_| Err(anyhow!("it cannot be drawn")))
}

/// An error for a picture of more than [`MOST_PIXELS`].
fn ensure_pixels(width: u32, height: u32) -> anyhow::Result<()> {
    ensure!(
        u64::from(width) * u64::from(height) <= MOST_PIXELS,
        "{width}x{height} pixels are too many"
    );
    Ok(())
}
