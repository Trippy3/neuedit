//! The pictures of one document, in its text.
//!
//! A picture is read when it is drawn first, and kept while the document is open, unless
//! all documents together keep too much ([`memory`]). One that was let go of leaves an
//! empty picture of its size, so that nothing moves, and is read again when it is drawn.
//!
//! The files are followed on disk. While a changed one cannot be read, the picture from
//! before stays, and the status line says so.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use futures::channel::mpsc;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    App, AppContext as _, Context, Entity, EntityId, Hsla, ImageCacheError, ImageSource,
    RenderImage, SharedString, Task, Window,
};
use image::{Frame, RgbaImage};
use ne_core::picture::Refusal;
use ne_core::{status, told};

use super::memory::{self, Held, ShownBy};
use super::notice::{self, Texts};
use super::{Drawing, FileMark, Found, Picture, load};
use crate::disk_watch::{self, Ping, WatchId, next_ping};

/// The most files of a document to watch. The others are looked at when its tab is selected.
const MOST_WATCHED: usize = 512;

type Answer = Option<Result<Arc<RenderImage>, ImageCacheError>>;

pub struct Shelf {
    pictures: BTreeMap<Picture, Kept>,
    texts: Texts,
    shown_by: ShownBy,
    /// The draw that goes on, or the last one ([`memory::now`]).
    draw: u64,
    drawing: bool,
    ping: Ping,
    watch: Option<WatchId>,
    _follow: Task<()>,
}

/// What is known of a picture.
#[derive(Default)]
struct Kept {
    image: Option<Arc<RenderImage>>,
    /// What `image` takes; nothing for an empty one in its place.
    bytes: u64,
    /// Why the file as it is now is not shown.
    refusal: Option<Refusal>,
    /// The file as it was when it was read last.
    mark: Option<FileMark>,
    /// Where its path led, once it is known.
    file: Option<PathBuf>,
    reading: Option<Task<()>>,
    /// The file may have changed while it was read.
    again: bool,
    notice: Option<Notice>,
    /// The draw it was in last.
    drawn: u64,
    /// Who drew it, and is to do so again when it changes.
    views: HashSet<EntityId>,
}

/// The words in the place of a picture, and what they were drawn for.
struct Notice {
    text: String,
    told: &'static str,
    color: Hsla,
    drawing: Drawing,
}

impl Kept {
    fn is_held(&self) -> bool {
        self.bytes > 0
    }

    fn answer(&self) -> Answer {
        match (&self.image, &self.refusal) {
            (Some(image), None) => Some(Ok(image.clone())),
            (Some(image), Some(_)) if self.is_held() => Some(Ok(image.clone())),
            (_, Some(refusal)) => Some(Err(ImageCacheError::Other(Arc::new(
                refusal.clone().into(),
            )))),
            (None, None) => None,
        }
    }
}

impl Shelf {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let (ping, mut pings) = mpsc::unbounded();
        memory::opened(cx.weak_entity(), cx);
        cx.on_release(|this, cx| this.close(cx)).detach();
        let follow = cx.spawn(async move |this, cx| {
            while next_ping(&mut pings).await {
                if this.update(cx, |this, cx| this.look_again(cx)).is_err() {
                    break;
                }
            }
        });
        Self {
            pictures: BTreeMap::new(),
            texts: Texts::default(),
            shown_by: ShownBy::default(),
            draw: 0,
            drawing: false,
            ping,
            watch: None,
            _follow: follow,
        }
    }

    /// The tab of `document`, which shows them, was selected or deselected.
    pub fn set_on_screen(&mut self, document: EntityId, shows: bool, cx: &mut Context<Self>) {
        if !self.shown_by.set(document, shows) {
            return;
        }
        if shows {
            // The files may have changed while nobody looked.
            let _ = self.ping.unbounded_send(());
        }
        memory::make_room(cx);
    }

    /// The text changed. What could not be shown may not be in it any more, or the user
    /// is mending it: those still there are tried again when they are drawn.
    pub fn text_changed(&mut self) {
        self.pictures
            .retain(|_, kept| kept.refusal.is_none() || kept.is_held());
    }

    /// What the status line says about pictures that are not shown as they are now.
    pub fn status(&self) -> Option<String> {
        let refused = self.pictures.iter().filter_map(|(picture, kept)| {
            let refusal = kept.refusal.as_ref()?;
            // One no longer in the text may still be kept.
            let counts = !kept.is_held() || kept.drawn == self.draw;
            let name = picture.path()?.file_name()?.to_string_lossy();
            counts.then(|| (name.into_owned(), refusal, kept.is_held()))
        });
        status::pictures_label(&refused.collect::<Vec<_>>())
    }

    fn image(&mut self, picture: &Picture, view: EntityId, cx: &mut Context<Self>) -> Answer {
        self.begin_draw(cx);
        let draw = self.draw;
        let kept = self.pictures.entry(picture.clone()).or_default();
        kept.drawn = draw;
        kept.views.insert(view);
        if !kept.is_held() && kept.refusal.is_none() && kept.reading.is_none() {
            self.read(picture, cx);
        }
        self.pictures.get(picture)?.answer()
    }

    /// What stands in the place of `picture`, which is not shown.
    fn notice(
        this: &Entity<Self>,
        picture: &Picture,
        name: &str,
        window: &Window,
        cx: &mut App,
    ) -> Option<Drawing> {
        let shelf = this.read(cx);
        let kept = shelf.pictures.get(picture)?;
        let told = kept.refusal.as_ref()?.told();
        let color = cx.theme().muted_foreground;
        let file = || Some(picture.path()?.file_name()?.to_string_lossy().into_owned());
        let text = shelf.texts.of(name).or_else(file).unwrap_or_default();
        if let Some(notice) = &kept.notice
            && (&notice.text, notice.told, notice.color) == (&text, told, color)
        {
            return Some(notice.drawing.clone());
        }
        let drawing = notice::draw(&text, told, window, cx);
        this.update(cx, |shelf, _| {
            shelf.pictures.get_mut(picture)?.notice = Some(Notice {
                text,
                told,
                color,
                drawing: drawing.clone(),
            });
            Some(drawing)
        })
    }

    /// Learns what the text says about its pictures.
    pub fn texts(&self) -> Texts {
        self.texts.clone()
    }

    /// All pictures asked for until the window is drawn are on the screen together.
    fn begin_draw(&mut self, cx: &mut Context<Self>) {
        if self.drawing {
            return;
        }
        self.drawing = true;
        self.draw = memory::now();
        let this = cx.weak_entity();
        cx.defer(move |cx| {
            let _ = this.update(cx, |this, _| this.drawing = false);
        });
    }

    fn read(&mut self, picture: &Picture, cx: &mut Context<Self>) {
        let Some(kept) = self.pictures.get_mut(picture) else {
            return;
        };
        if matches!(picture, Picture::WithoutFolder(_)) {
            kept.refusal = Some(Refusal::NoFolder);
            return;
        }
        let known = kept.is_held() || kept.refusal.is_some();
        let mark = kept.mark.filter(|_| known);
        let renderer = cx.svg_renderer();
        let picture = picture.clone();
        kept.again = false;
        kept.reading = Some(cx.spawn(async move |this, cx| {
            let from = picture.clone();
            let found = cx.background_spawn(async move { load(&from, mark, renderer).await });
            let found = found.await;
            let _ = this.update(cx, |this, cx| this.on_read(&picture, found, cx));
        }));
    }

    fn on_read(&mut self, picture: &Picture, found: Found, cx: &mut Context<Self>) {
        let Some(kept) = self.pictures.get_mut(picture) else {
            return;
        };
        kept.reading = None;
        let moved = kept.file != found.file;
        kept.file = found.file;
        if let Some(read) = found.read {
            kept.mark = read.mark;
            let old = match read.picture {
                Ok(image) => {
                    kept.bytes = bytes(&image);
                    kept.refusal = None;
                    kept.image.replace(image)
                }
                Err(refusal) => {
                    if kept.refusal.as_ref() != Some(&refusal) {
                        let told = format!("picture not shown: {picture}: {refusal}");
                        eprintln!("{}", told::line(&told));
                    }
                    kept.refusal = Some(refusal);
                    None
                }
            };
            for view in kept.views.drain() {
                App::notify(cx, view);
            }
            if let Some(old) = old {
                cx.drop_image(old, None);
            }
            memory::make_room(cx);
            cx.notify();
        }
        let again = kept.again;
        if moved {
            self.follow(cx);
        }
        // It may have changed between being read and being watched.
        if again || moved {
            self.read(picture, cx);
        }
    }

    /// Watch the files the pictures are in now.
    fn follow(&mut self, cx: &mut Context<Self>) {
        let mut paths = Vec::new();
        for (picture, kept) in &self.pictures {
            let Some(path) = picture.path() else { continue };
            paths.push(path.to_path_buf());
            paths.extend(kept.file.clone().filter(|file| file != path));
        }
        paths.truncate(MOST_WATCHED);
        match self.watch {
            Some(watch) => disk_watch::rewatch(watch, paths, cx),
            None => self.watch = Some(disk_watch::watch(paths, self.ping.clone(), cx)),
        }
    }

    /// Read again what changed on disk. What nobody looks at can wait.
    fn look_again(&mut self, cx: &mut Context<Self>) {
        if !self.shown_by.is_some() {
            return;
        }
        let mut due = Vec::new();
        for (picture, kept) in &mut self.pictures {
            if kept.reading.is_some() {
                kept.again = true;
            } else if picture.path().is_some() && (kept.is_held() || kept.refusal.is_some()) {
                due.push(picture.clone());
            }
        }
        for picture in due {
            self.read(&picture, cx);
        }
    }

    fn close(&mut self, cx: &mut App) {
        if let Some(watch) = self.watch.take() {
            disk_watch::unwatch(watch, cx);
        }
        for (_, kept) in std::mem::take(&mut self.pictures) {
            if let Some(image) = kept.image {
                cx.drop_image(image, None);
            }
        }
    }
}

impl memory::Keeper for Shelf {
    fn held(&self) -> Vec<Held> {
        let held = self.pictures.values().map(|kept| Held {
            bytes: kept.bytes,
            on_screen: self.shown_by.is_some() && kept.drawn == self.draw,
            looked_at: kept.drawn,
        });
        held.collect()
    }

    fn let_go(&mut self, which: &[usize], cx: &mut App) {
        for (index, kept) in self.pictures.values_mut().enumerate() {
            if !which.contains(&index) {
                continue;
            }
            kept.bytes = 0;
            if let Some(image) = kept.image.take() {
                kept.image = Some(empty_like(&image));
                cx.drop_image(image, None);
            }
        }
    }
}

/// `picture` as the text of the document of `shelf` shows it.
pub fn source(shelf: &Entity<Shelf>, picture: Picture) -> ImageSource {
    let shelf = shelf.clone();
    ImageSource::Custom(Arc::new(move |window, cx| {
        let view = window.current_view();
        shelf.update(cx, |shelf, cx| shelf.image(&picture, view, cx))
    }))
}

/// The picture in the file `path`, which the text calls `name`. Why it is not shown stands
/// in its place.
pub fn file(shelf: &Entity<Shelf>, path: PathBuf, name: SharedString) -> ImageSource {
    or_notice(shelf, Picture::File(path.into()), name)
}

/// What stands in the place of a picture whose document has no folder to find it from.
pub fn without_folder(shelf: &Entity<Shelf>, name: SharedString) -> ImageSource {
    or_notice(shelf, Picture::WithoutFolder(name.as_ref().into()), name)
}

fn or_notice(shelf: &Entity<Shelf>, picture: Picture, name: SharedString) -> ImageSource {
    let shelf = shelf.clone();
    ImageSource::Custom(Arc::new(move |window, cx| {
        let view = window.current_view();
        let answer = shelf.update(cx, |shelf, cx| shelf.image(&picture, view, cx));
        if !matches!(answer, Some(Err(_))) {
            return answer;
        }
        let Some(notice) = Shelf::notice(&shelf, &picture, &name, window, cx) else {
            return answer;
        };
        let notice = Picture::Drawing(notice);
        match shelf.update(cx, |shelf, cx| shelf.image(&notice, view, cx)) {
            Some(Err(_)) => answer,
            drawn => drawn,
        }
    }))
}

/// The drawing, made from what is written in the document.
pub fn drawing(shelf: &Entity<Shelf>, drawing: Drawing) -> ImageSource {
    source(shelf, Picture::Drawing(drawing))
}

/// What the frames of `image` take.
fn bytes(image: &RenderImage) -> u64 {
    let frames = (0..image.frame_count()).filter_map(|index| image.as_bytes(index));
    frames.map(|frame| frame.len() as u64).sum()
}

/// A picture as large as `image` with nothing on it. Its memory is asked for, but never
/// written, so the system does not give it any.
fn empty_like(image: &RenderImage) -> Arc<RenderImage> {
    let size = image.size(0);
    let side = |pixels: i32| u32::try_from(pixels).unwrap_or(1).max(1);
    let empty = RgbaImage::new(side(size.width.0), side(size.height.0));
    Arc::new(RenderImage::new([Frame::new(empty)]))
}

impl Picture {
    fn path(&self) -> Option<&Path> {
        match self {
            Self::File(path) => Some(path),
            Self::WithoutFolder(_) | Self::Drawing(_) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_picture_is_as_large_as_the_one_it_stands_for() {
        let frame = || Frame::new(RgbaImage::new(3, 2));
        let moving = RenderImage::new(vec![frame(), frame()]);
        assert_eq!(bytes(&moving), 2 * 3 * 2 * 4);
        let empty = empty_like(&moving);
        assert_eq!((empty.size(0), empty.frame_count()), (moving.size(0), 1));
    }

    #[test]
    fn what_was_let_go_of_and_then_broke_is_not_shown_as_empty() {
        let image = Arc::new(RenderImage::new([Frame::new(RgbaImage::new(1, 1))]));
        let mut kept = Kept {
            image: Some(image),
            bytes: 4,
            refusal: Some(Refusal::Broken(String::new())),
            ..Kept::default()
        };
        assert!(matches!(kept.answer(), Some(Ok(_))));
        kept.bytes = 0;
        assert!(matches!(kept.answer(), Some(Err(_))));
    }
}
