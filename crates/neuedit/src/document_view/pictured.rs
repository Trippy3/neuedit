//! A document that is a picture: it has no text, no source and nothing to save. Its file is
//! followed on disk like any other, but read as a picture, and only while it is looked at.

use std::path::{Path, PathBuf};

use gpui_kit::*;
use ne_core::disk::Stamp;
use ne_core::kind::FileKind;
use ne_core::picture::Refusal;
use ne_core::told;

use super::{DiskStatus, DocumentView};
use crate::actions::{OwnSize, ZoomIn, ZoomOut, ZoomToFit};
use crate::disk_watch::next_ping;
use crate::picture::shelf::Shelf;
use crate::picture_view::{self, Checked, Found, PictureView};

/// The picture of a document, and what is known of its file.
#[derive(Clone)]
pub(super) struct Pictured {
    pub view: Entity<PictureView>,
    /// The file as last read, whether it could be shown or not.
    seen: Option<Stamp>,
}

/// What to do about a file that may have changed.
enum Ask {
    Read(PathBuf, Option<Stamp>),
    /// Nobody looks at it: reading it can wait.
    OnlyWhetherItIsThere(PathBuf),
}

impl DocumentView {
    /// Show the document as a picture, to be read once its tab is selected.
    pub(super) fn show_picture(
        &mut self,
        carried: Option<Pictured>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pictured = carried.unwrap_or_else(|| Pictured {
            view: cx.new(PictureView::new),
            seen: None,
        });
        // The status line follows the zoom.
        let subscription = cx.observe(&pictured.view, |_, _, cx| cx.notify());
        self.subscriptions.push(subscription);
        self.pictured = Some(pictured);
        self.follow_picture(window, cx);
    }

    fn follow_picture(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut pings = self.watch_file(cx);
        self.tasks.push(cx.spawn_in(window, async move |this, cx| {
            while next_ping(&mut pings).await {
                let Ok(ask) = this.update(cx, |this, cx| this.ask_for_picture(cx)) else {
                    break;
                };
                let checked = cx.background_spawn(async move {
                    match ask? {
                        Ask::Read(path, seen) => Some(picture_view::check(&path, seen).await),
                        Ask::OnlyWhetherItIsThere(path) => {
                            let gone = picture_view::is_gone(&path);
                            let found = if gone { Found::Gone } else { Found::Same };
                            Some(Checked::Read(ne_core::disk::leads_to(&path), found))
                        }
                    }
                });
                let Some(checked) = checked.await else {
                    continue;
                };
                if this
                    .update(cx, |this, cx| this.on_picture(checked, cx))
                    .is_err()
                {
                    break;
                }
            }
        }));
        self.recheck_disk();
    }

    fn ask_for_picture(&self, cx: &App) -> Option<Ask> {
        let pictured = self.pictured.as_ref()?;
        let path = self.path()?.to_path_buf();
        if !self.active {
            return Some(Ask::OnlyWhetherItIsThere(path));
        }
        let view = pictured.view.read(cx);
        // One that was let go of is read again, though its file is the same.
        let known = view.is_held() || view.is_refused();
        Some(Ask::Read(path, pictured.seen.filter(|_| known)))
    }

    fn on_picture(&mut self, checked: Checked, cx: &mut Context<Self>) {
        let Checked::Read(file, found) = checked else {
            self.recheck_disk();
            return;
        };
        self.follow_where_it_leads(file, cx);
        let file = self.file().map(Path::to_path_buf).unwrap_or_default();
        let Some(pictured) = &mut self.pictured else {
            return;
        };
        match found {
            Found::Same => {
                let refused = pictured.view.read(cx).stays_old();
                if !refused {
                    self.set_disk(DiskStatus::InSync, cx);
                }
            }
            Found::Gone => {
                let view = pictured.view.clone();
                // What was seen is still shown. Without that, there is nothing to show.
                view.update(cx, |view, cx| {
                    if !view.is_held() {
                        let gone = Refusal::Unreadable("it is not there".into());
                        view.take(Err(gone), cx);
                    }
                });
                pictured.seen = None;
                self.set_disk(DiskStatus::Deleted, cx);
            }
            Found::New(stamp, read) => {
                pictured.seen = stamp;
                if let Err(refusal) = &read {
                    let path = file.display();
                    let error = told::line(&format!("picture not shown: {path}: {refusal}"));
                    eprintln!("{error}");
                }
                let told = read.as_ref().err().map(Refusal::told);
                let view = pictured.view.clone();
                view.update(cx, |view, cx| view.take(read, cx));
                let stays_old = view.read(cx).stays_old();
                self.set_disk(
                    match told {
                        Some(told) if stays_old => DiskStatus::Unreadable(told.into()),
                        _ => DiskStatus::InSync,
                    },
                    cx,
                );
            }
        }
    }

    /// Show the pictures in rendered Markdown from `shelf`.
    pub(super) fn show_pictures_of(&mut self, shelf: Entity<Shelf>, cx: &mut Context<Self>) {
        // The status line tells which of them cannot be shown.
        let subscription = cx.observe(&shelf, |_, _, cx| cx.notify());
        self.subscriptions.push(subscription);
        self.shelf = Some(shelf);
    }

    /// The rendered Markdown shows another text.
    pub(super) fn shown_text_changed(&mut self, cx: &mut Context<Self>) {
        if let Some(shelf) = &self.shelf {
            shelf.update(cx, |shelf, _| shelf.text_changed());
        }
    }

    /// The tab was selected or deselected.
    pub(super) fn pictures_on_screen(&mut self, cx: &mut Context<Self>) {
        let (this, active) = (cx.entity_id(), self.active);
        if let Some(shelf) = &self.shelf {
            shelf.update(cx, |shelf, cx| shelf.set_on_screen(this, active, cx));
        }
        let Some(pictured) = &self.pictured else {
            return;
        };
        let view = pictured.view.clone();
        view.update(cx, |view, cx| view.set_on_screen(this, active, cx));
        if active {
            // It may have changed, or been let go of, while it was hidden.
            self.recheck_disk();
        }
    }

    /// The commands and keys for a picture, on the document's element.
    pub(super) fn picture_actions(
        &self,
        element: Stateful<Div>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        if self.kind != FileKind::Picture {
            return element;
        }
        element
            .on_action(cx.listener(|this, _: &ZoomIn, _, cx| {
                this.with_picture(cx, |view, cx| view.zoom_step(true, cx));
            }))
            .on_action(cx.listener(|this, _: &ZoomOut, _, cx| {
                this.with_picture(cx, |view, cx| view.zoom_step(false, cx));
            }))
            .on_action(cx.listener(|this, _: &ZoomToFit, _, cx| {
                this.with_picture(cx, PictureView::zoom_to_fit);
            }))
            .on_action(cx.listener(|this, _: &OwnSize, _, cx| {
                this.with_picture(cx, PictureView::own_size);
            }))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                let moved =
                    this.with_picture(cx, |view, cx| view.move_with_key(&event.keystroke, cx));
                if moved == Some(true) {
                    cx.stop_propagation();
                }
            }))
    }

    fn with_picture<T>(
        &self,
        cx: &mut Context<Self>,
        work: impl FnOnce(&mut PictureView, &mut Context<PictureView>) -> T,
    ) -> Option<T> {
        let view = self.pictured.as_ref()?.view.clone();
        Some(view.update(cx, work))
    }
}
