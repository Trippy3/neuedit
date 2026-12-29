//! Moving a document into another window.
//!
//! A view cannot move between windows: the editor, the WebView and the subscriptions
//! belong to the window they were made in. So the document's state is carried
//! ([`Carried`]) and its view made again there ([`DocumentView::adopt`]):
//!
//! - kept as they are: the paths, the file as read (text, format, stamp), the unsaved
//!   mark, the disk status, the page's bytes (`html::PageBytes`) and the file the page
//!   was made from, the mode;
//! - moved whole: the Markdown view, which belongs to no window, with its scroll and the
//!   pictures in it, and a picture, with its place;
//! - made again: the editor, holding the unsaved text, with its cursor and scroll (not
//!   its undo history, which the editor keeps to itself); the WebView, from the page's
//!   bytes, scrolled where it was. The WebView is made first ([`NewPage`]), before the
//!   state is taken: it takes a while, and can fail. Then the document does not move, and
//!   keeps its edits where it is;
//! - set up again: the watch, the subscriptions and the focus. The watch checks the
//!   file once it is set up, so the status carried is brought up to date.

use std::path::PathBuf;
use std::sync::Arc;

use futures::channel::mpsc::UnboundedReceiver;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::text::TextViewState;
use gpui_kit::*;
use ne_core::kind::{FileKind, Mode};

use super::pictured::Pictured;
use super::svg::Drawing;
use super::{DiskStatus, DocumentView, Opened};
use crate::html::{self, PageScroll};
use crate::page_spot;
use crate::picture::shelf::Shelf;
use crate::svg_page::{self, Told};

/// A document's state, on its way to another window.
pub struct Carried {
    path: PathBuf,
    opened_by: PathBuf,
    identity: PathBuf,
    kind: FileKind,
    mode: Mode,
    opened: Result<Opened, String>,
    dirty: bool,
    disk: DiskStatus,
    editor: Option<EditorPlace>,
    text_view: Option<Entity<TextViewState>>,
    pictured: Option<Pictured>,
    shelf: Option<Entity<Shelf>>,
    drawing: Option<Drawing>,
    page: Option<html::PageBytes>,
    preview_from: Option<PathBuf>,
    page_scroll: Option<PageScroll>,
    /// The page made in the new window ([`Carried::take_page`]).
    preview: Option<html::Preview>,
    /// What that page tells, if it is one of an SVG.
    told: Option<UnboundedReceiver<Told>>,
}

impl Carried {
    /// Take `made`, the page made in `window` for this document, along. If the document
    /// has come to show another page since, that one is made now.
    pub fn take_page(
        &mut self,
        made: Option<NewPage>,
        window: &mut Window,
        cx: &mut App,
    ) -> anyhow::Result<()> {
        let source = page_source(&self.opened, &self.page, &self.preview_from, &self.drawing);
        let made = match (made, source) {
            (Some(made), Some(source)) if made.shows(&source) => Some(made),
            (_, source) => NewPage::make(source, window, cx)?,
        };
        if let Some(made) = made {
            self.preview = Some(made.preview);
            self.told = made.told;
        }
        Ok(())
    }
}

/// The file a document's page is made from, and the page's bytes.
pub struct PageSource {
    file: PathBuf,
    page: html::PageBytes,
    drawing: Option<Drawing>,
}

/// A document's page, made in the window the document is about to move into.
pub struct NewPage {
    preview: html::Preview,
    told: Option<UnboundedReceiver<Told>>,
    file: PathBuf,
    bytes: Arc<[u8]>,
}

impl NewPage {
    /// Make the page of `source` in `window`; a document without a page has none to make.
    pub fn make(
        source: Option<PageSource>,
        window: &mut Window,
        cx: &mut App,
    ) -> anyhow::Result<Option<Self>> {
        let Some(PageSource {
            file,
            page,
            drawing,
        }) = source
        else {
            return Ok(None);
        };
        let bytes = page.get();
        let dark = cx.theme().mode.is_dark();
        let (preview, told) = match drawing {
            Some(Drawing { checked, place, .. }) => {
                let (preview, told) = svg_page::build(page, &checked, place, dark, window, cx)?;
                (preview, Some(told))
            }
            None => (html::build(&file, page, dark, window, cx)?, None),
        };
        Ok(Some(Self {
            preview,
            told,
            file,
            bytes,
        }))
    }

    /// Whether this is still the page of `source`.
    fn shows(&self, source: &PageSource) -> bool {
        self.file == source.file && Arc::ptr_eq(&self.bytes, &source.page.get())
    }
}

fn page_source(
    opened: &Result<Opened, String>,
    page: &Option<html::PageBytes>,
    file: &Option<PathBuf>,
    drawing: &Option<Drawing>,
) -> Option<PageSource> {
    match (opened, page, file) {
        (Ok(_), Some(page), Some(file)) => Some(PageSource {
            file: file.clone(),
            page: page.clone(),
            drawing: drawing.clone(),
        }),
        _ => None,
    }
}

/// The editor's text, and where its cursor and view were.
struct EditorPlace {
    text: String,
    cursor: usize,
    scroll: Point<Pixels>,
}

impl DocumentView {
    /// Ask the page where it is scrolled to, to carry that along. Resolves to `None`
    /// at once without a page.
    pub fn page_scroll(&self, cx: &App) -> futures::channel::oneshot::Receiver<Option<PageScroll>> {
        match &self.webview {
            Some(webview) => html::page_scroll(webview.read(cx)),
            None => {
                let (sender, receiver) = futures::channel::oneshot::channel();
                let _ = sender.send(None);
                receiver
            }
        }
    }

    /// What the document's page is to be made from in another window, if it shows one.
    pub fn page_source(&self) -> Option<PageSource> {
        page_source(&self.opened, &self.page, &self.preview_from, &self.drawing)
    }

    /// Whether the document may move into another window now: not while text is being
    /// composed, which belongs to this window's input method.
    pub fn can_move(&self, cx: &App) -> bool {
        !self.is_composing(cx)
    }

    /// The document's state, to move it into another window; `None` when it may not move
    /// ([`Self::can_move`]).
    pub fn carry(&self, page_scroll: Option<PageScroll>, cx: &App) -> Option<Carried> {
        if !self.can_move(cx) {
            return None;
        }
        let editor = self.editor.as_ref().map(|editor| {
            let editor = editor.read(cx);
            EditorPlace {
                text: editor.value().to_string(),
                cursor: editor.cursor(),
                scroll: editor.scroll_offset(),
            }
        });
        Some(Carried {
            path: self.path.clone(),
            opened_by: self.opened_by.clone(),
            identity: self.identity.clone(),
            kind: self.kind,
            mode: self.mode,
            opened: self.opened.clone(),
            dirty: self.dirty,
            disk: self.disk.clone(),
            editor,
            text_view: self.text_view.clone(),
            pictured: self.pictured.clone(),
            shelf: self.shelf.clone(),
            drawing: self.drawing.clone(),
            page: self.page.clone(),
            preview_from: self.preview_from.clone(),
            page_scroll,
            preview: None,
            told: None,
        })
    }

    /// The document `carried` brought, shown in `window`, with the page made for it
    /// there ([`Carried::take_page`]).
    pub fn adopt(carried: Carried, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let Carried {
            path,
            opened_by,
            identity,
            kind,
            mode,
            opened,
            dirty,
            disk,
            editor,
            text_view,
            pictured,
            shelf,
            drawing,
            page,
            preview_from,
            page_scroll,
            preview,
            told,
        } = carried;
        let mut this = Self::empty(path, identity, kind, opened, cx);
        this.watch_keys(window, cx);
        this.opened_by = opened_by;
        this.mode = mode;
        this.dirty = dirty;
        this.disk = disk;
        this.set_text_view(text_view, cx);
        if let Some(shelf) = shelf {
            this.show_pictures_of(shelf, cx);
        }
        if let Some(place) = editor {
            this.make_editor(place.text, window, cx);
            if let Some(editor) = &this.editor {
                editor.update(cx, |editor, cx| {
                    editor.set_selected_range(place.cursor..place.cursor, cx);
                    editor.set_scroll_offset(place.scroll, cx);
                });
            }
        }
        if let (Some(mut preview), Some(page), Some(file)) = (preview, page, preview_from) {
            let loaded = preview.loaded.take();
            this.show_preview(preview, window, cx);
            this.drawing = drawing;
            if let Some(told) = told {
                this.follow_svg_page(told, window, cx);
            }
            if let (Some(scroll), Some(loaded)) = (page_scroll, loaded) {
                this.scroll_when_loaded(loaded, scroll, window, cx);
            }
            this.preview_from = Some(file);
            this.page = Some(page);
        }
        if pictured.is_some() {
            this.show_picture(pictured, window, cx);
        } else if this.opened.is_ok() {
            this.refresh_counts(cx);
            this.follow_disk(window, cx);
        }
        // Plain text is always in the editor (`FileKind::initial_mode`).
        if this.mode == Mode::Source && this.editor.is_some() {
            this.focus_editor(window, cx);
        } else {
            this.focus_handle.focus(window, cx);
        }
        this
    }

    /// Tell the user the document stayed in this window, and why.
    pub fn report_not_moved(&mut self, reason: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.report(
            &format!(
                "新しいウィンドウにページを作れなかったので、タブを移しませんでした。{reason}"
            ),
            window,
            cx,
        );
    }

    /// Scroll the page to `scroll` once it has loaded, as placing on switching does
    /// (`spot.rs`): not once the user has done something meanwhile, here or in the page,
    /// nor on another page than this one.
    fn scroll_when_loaded(
        &mut self,
        loaded: futures::channel::oneshot::Receiver<()>,
        scroll: PageScroll,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(page) = self.webview.as_ref().map(Entity::entity_id) else {
            return;
        };
        let generation = self.spots.current();
        let asked = page_spot::now();
        self.tasks.push(cx.spawn_in(window, async move |this, cx| {
            if loaded.await.is_err() {
                return;
            }
            let _ = this.update(cx, |this, cx| {
                if let Some(webview) = &this.webview
                    && webview.entity_id() == page
                    && this.spots.current() == generation
                {
                    page_spot::scroll_back(webview.read(cx), scroll, asked);
                }
            });
        }));
    }
}
