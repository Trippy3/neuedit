//! Pictures in a document, checked before GPUI draws them.
//!
//! GPUI's own loader draws an SVG with whatever it names, any file of the user's
//! included, and with as much memory as it asks for. So no path of a document reaches that
//! loader: a picture is read and checked here, and GPUI gets the bytes that passed.

mod cost;
mod expand;
pub mod memory;
pub mod notice;
pub mod raster;
pub mod shelf;
mod svg;
pub mod written;

use std::cmp::Ordering;
use std::fmt;
use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use anyhow::{Context as _, anyhow};
use futures::lock::{Mutex, MutexGuard};
use gpui_kit::{RenderImage, SvgRenderer};
use ne_core::disk;
use ne_core::picture::{MOST_BYTES, Refusal};

/// Files and pictures over these are taken one at a time, whichever document they are in.
const LARGE_FILE_BYTES: u64 = 8 * 1024 * 1024;
pub const LARGE_PIXELS: u64 = 4_000_000;

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Picture {
    File(Arc<Path>),
    /// Named in a document that has no folder.
    WithoutFolder(Arc<str>),
    Drawing(Drawing),
}

impl fmt::Display for Picture {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::File(path) => path.display().fmt(f),
            Self::WithoutFolder(name) => name.fmt(f),
            Self::Drawing(_) => f.write_str("a drawing"),
        }
    }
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

impl PartialEq for Drawing {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl Eq for Drawing {}

impl PartialOrd for Drawing {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Drawing {
    fn cmp(&self, other: &Self) -> Ordering {
        self.id.cmp(&other.id)
    }
}

/// What tells that a file changed, without reading it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FileMark {
    bytes: u64,
    changed: Option<SystemTime>,
    /// Another file put in its place may be as large and as old.
    #[cfg(unix)]
    file: (u64, u64),
    /// When the system saw it change. Programs can set the time above, but not this one.
    #[cfg(unix)]
    seen_to_change: (i64, i64),
}

impl FileMark {
    fn of(path: &Path) -> Option<Self> {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt as _;
        let file = std::fs::metadata(path).ok()?;
        Some(Self {
            bytes: file.len(),
            changed: file.modified().ok(),
            #[cfg(unix)]
            file: (file.dev(), file.ino()),
            #[cfg(unix)]
            seen_to_change: (file.ctime(), file.ctime_nsec()),
        })
    }

    /// Whether the file may be written once more and keep this mark: clocks of file systems
    /// go in steps, some of 2 seconds. A file read so soon after it changed is read again.
    fn is_too_young(&self) -> bool {
        const STEP: Duration = Duration::from_secs(2);
        let age = |time: SystemTime| time.elapsed().unwrap_or_default();
        #[cfg(unix)]
        let changed = u64::try_from(self.seen_to_change.0)
            .ok()
            .map(|seconds| SystemTime::UNIX_EPOCH + Duration::from_secs(seconds));
        #[cfg(not(unix))]
        let changed = self.changed;
        changed.is_none_or(|time| age(time) < STEP)
    }
}

/// What came of reading a picture.
struct Found {
    /// Where its path led ([`disk::leads_to`]).
    file: Option<PathBuf>,
    /// `None`: the file has not changed.
    read: Option<Read>,
}

struct Read {
    /// The file as it was before it was read.
    mark: Option<FileMark>,
    picture: Result<Arc<RenderImage>, Refusal>,
}

/// Reads `picture`, unless its file is as it was at `seen`.
async fn load(picture: &Picture, seen: Option<FileMark>, renderer: SvgRenderer) -> Found {
    match picture {
        Picture::File(path) => {
            let file = disk::leads_to(path);
            let mark = FileMark::of(path);
            let read = if mark.is_some() && mark == seen {
                None
            } else {
                let mark = mark.filter(|mark| !mark.is_too_young());
                let picture = load_file(path, renderer).await;
                Some(Read { mark, picture })
            };
            Found { file, read }
        }
        Picture::WithoutFolder(_) => Found {
            file: None,
            read: Some(Read {
                mark: None,
                picture: Err(Refusal::NoFolder),
            }),
        },
        Picture::Drawing(drawing) => {
            let _turn = turn().await;
            let drawn = guarded(|| draw(drawing.svg.as_bytes(), &renderer));
            let read = Read {
                mark: None,
                picture: drawn.map_err(refusal),
            };
            Found {
                file: None,
                read: Some(read),
            }
        }
    }
}

/// Why a file of a picture could not be read.
pub fn not_read(error: &io::Error) -> Refusal {
    match error.kind() {
        io::ErrorKind::InvalidData => Refusal::TooLarge(disk::why(error)),
        _ => Refusal::Unreadable(disk::why(error)),
    }
}

/// Why a picture that was read is not shown. The checks say so themselves if it is too large.
fn refusal(error: anyhow::Error) -> Refusal {
    let told = error.downcast::<Refusal>();
    told.unwrap_or_else(|error| Refusal::Broken(format!("{error:#}")))
}

/// Waits for the turn of a picture that takes much memory.
pub async fn turn() -> MutexGuard<'static, ()> {
    static TURN: Mutex<()> = Mutex::new(());
    TURN.lock().await
}

async fn load_file(path: &Path, renderer: SvgRenderer) -> Result<Arc<RenderImage>, Refusal> {
    let mut held = None;
    // How large it is only decides about the turn: reading it checks again.
    if std::fs::metadata(path).is_ok_and(|file| file.len() > LARGE_FILE_BYTES) {
        held = Some(turn().await);
    }
    let bytes = disk::read_at_most(path, MOST_BYTES).map_err(|error| not_read(&error))?;
    let raster = raster::look(&bytes).map_err(refusal)?;
    let large = raster.is_none_or(|raster| raster.pixels() > LARGE_PIXELS);
    if large && held.is_none() {
        held = Some(turn().await);
    }
    let drawn = guarded(|| match raster {
        Some(raster) => raster::decode(bytes, raster, renderer),
        None => draw(&bytes, &renderer),
    });
    drop(held);
    drawn.map_err(refusal)
}

/// The SVG in `bytes`, drawn as GPUI draws one, without what the checks take out.
fn draw(bytes: &[u8], renderer: &SvgRenderer) -> anyhow::Result<Arc<RenderImage>> {
    let checked = svg::check(bytes)?;
    renderer
        .render_single_frame(checked.text.as_bytes(), checked.scale)
        .context("drawing it")
}

/// What `work` gives, or an error if a library panics over a broken picture.
pub fn guarded<T>(work: impl FnOnce() -> anyhow::Result<T>) -> anyhow::Result<T> {
    catch_unwind(AssertUnwindSafe(work)).unwrap_or_else(|_| Err(anyhow!("it cannot be drawn")))
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;
    use std::sync::Arc;

    use futures::executor::block_on;
    use gpui_kit::{RenderImage, SvgRenderer};
    use ne_core::picture::{MOST_BYTES, Refusal};

    use super::raster::tests::png_of;
    use super::{Drawing, FileMark, Picture, load};
    use crate::assets::AppAssets;

    fn loaded(picture: &Picture) -> Result<Arc<RenderImage>, Refusal> {
        let renderer = SvgRenderer::new(Arc::new(AppAssets));
        let found = block_on(load(picture, None, renderer));
        found.read.expect("it was not read").picture
    }

    fn file(path: &Path) -> Result<Arc<RenderImage>, Refusal> {
        loaded(&Picture::File(path.into()))
    }

    /// The whole way of a picture into a document. What the checks are is tested with them.
    #[test]
    fn a_picture_brings_no_other_file_into_the_document() {
        let dir = tempfile::tempdir().unwrap();
        let red = dir.path().join("red.svg");
        let all = r#"<rect width="8" height="8" fill="red"/>"#;
        let svg = |inside: &str| {
            format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8">{inside}</svg>"#
            )
        };
        fs::write(&red, svg(all)).unwrap();
        assert!(file(&red).unwrap().as_bytes(0).unwrap().contains(&255));
        for name in [red.display().to_string(), "red.svg".into()] {
            let naming = svg(&format!(r#"<image href="{name}" width="8" height="8"/>"#));
            let path = dir.path().join("naming.svg");
            fs::write(&path, &naming).unwrap();
            for picture in [
                Picture::File(path.as_path().into()),
                Picture::Drawing(Drawing::new(naming)),
            ] {
                let shown = loaded(&picture).unwrap();
                assert!(shown.as_bytes(0).unwrap().iter().all(|part| *part == 0));
            }
        }
    }

    #[test]
    fn a_picture_that_takes_too_much_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.png");
        fs::write(&path, png_of(8001, 8000)).unwrap();
        assert_eq!(file(&path).unwrap_err().told(), "画像が大きすぎます");
        let long = fs::File::create(&path).unwrap();
        long.set_len(MOST_BYTES + 1).unwrap();
        assert_eq!(file(&path).unwrap_err().told(), "画像が大きすぎます");
        // It has no end.
        #[cfg(target_os = "linux")]
        assert_eq!(
            file(Path::new("/dev/zero")).unwrap_err().told(),
            "画像を読み込めません"
        );
    }

    #[test]
    fn a_file_put_in_the_place_of_another_is_told_apart() {
        let dir = tempfile::tempdir().unwrap();
        let (path, other) = (dir.path().join("a.png"), dir.path().join("b.png"));
        assert_eq!(FileMark::of(&path), None);
        fs::write(&path, "one").unwrap();
        fs::write(&other, "two").unwrap();
        let time = fs::metadata(&path).unwrap().modified().unwrap();
        let file = fs::File::options().write(true).open(&other).unwrap();
        file.set_modified(time).unwrap();
        let before = FileMark::of(&path);
        assert!(before.is_some());
        assert_eq!(FileMark::of(&path), before);
        fs::rename(&other, &path).unwrap();
        assert_ne!(FileMark::of(&path), before);
    }

    #[test]
    #[cfg(unix)]
    fn a_file_written_over_is_told_apart_though_it_looks_as_old_and_as_large() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.png");
        fs::write(&path, "one").unwrap();
        let time = fs::metadata(&path).unwrap().modified().unwrap();
        let before = FileMark::of(&path);
        std::thread::sleep(std::time::Duration::from_millis(30));
        fs::write(&path, "two").unwrap();
        let file = fs::File::options().write(true).open(&path).unwrap();
        file.set_modified(time).unwrap();
        assert_ne!(FileMark::of(&path), before);
    }
}
