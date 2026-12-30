//! Following the file on disk: an unedited document takes what another program wrote;
//! an edited one keeps its edits and is marked (`DiskStatus`), and saving then asks.
//!
//! Text still being composed in an input method counts as an edit the editor has not
//! reported yet: while it is there, nothing is reloaded, and the file is checked again
//! once the composition ends (committed, it is an edit; cancelled, it was not).
//!
//! An HTML document takes only HTML files: a link named `.html` that comes to lead to
//! another kind of file (data, say) is marked as unreadable, and the page keeps what it
//! showed.

use std::path::PathBuf;

use futures::channel::mpsc;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::*;
use ne_core::disk::Stamp;
use ne_core::document::{self, Decoded};
use ne_core::kind::FileKind;
use ne_core::outside::{self, Checked, Reaction};
use ne_core::rights::Rights;
use ne_core::told;

use super::{DocumentEvent, DocumentView, FileName, Opened, Place, may_hold};
use crate::disk_watch::{self, next_ping};
use crate::html;

/// How many times dropping the edits reads a link that moves while it is read.
const READ_TRIES: usize = 3;

/// How the file on disk stands against the document, as last checked.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum DiskStatus {
    #[default]
    InSync,
    /// Another program changed the file under unsaved edits.
    Changed,
    Deleted,
    /// Another program changed the file, but it could not be read back.
    Unreadable(String),
}

impl DiskStatus {
    /// What to tell the user, if anything.
    pub fn note(&self) -> Option<String> {
        match self {
            DiskStatus::InSync => None,
            DiskStatus::Changed => Some(
                "ほかのプログラムがこのファイルを変更しました。保存するときは、上書きするかを確かめます。"
                    .into(),
            ),
            DiskStatus::Deleted => Some(
                "ほかのプログラムがこのファイルを削除しました。保存すると作り直します。".into(),
            ),
            DiskStatus::Unreadable(reason) => Some(format!(
                "ほかのプログラムがこのファイルを変更しましたが、読み直せませんでした（{reason}）。"
            )),
        }
    }

    /// A word for the window title.
    pub fn title_word(&self) -> Option<&'static str> {
        match self {
            DiskStatus::InSync => None,
            DiskStatus::Changed | DiskStatus::Unreadable(_) => Some("外部で変更"),
            DiskStatus::Deleted => Some("削除済み"),
        }
    }
}

/// What a check was asked about, to tell whether its answer still applies.
struct Asked {
    held: Stamp,
    dirty: bool,
    generation: u64,
}

impl DocumentView {
    pub fn disk_status(&self) -> &DiskStatus {
        &self.disk
    }

    /// What to tell the user about the file on disk, if anything.
    pub fn disk_note(&self) -> Option<String> {
        match self.disk {
            DiskStatus::Deleted if self.pictured.is_some() => {
                Some("ほかのプログラムがこのファイルを削除しました。".into())
            }
            _ => self.disk.note(),
        }
    }

    /// Watch the file. Whoever is pinged through what this gives is to check it.
    pub(super) fn watch_file(&mut self, cx: &mut Context<Self>) -> mpsc::UnboundedReceiver<()> {
        let (ping, pings) = mpsc::unbounded();
        self.watch = Some(disk_watch::watch(self.watched_paths(), ping.clone(), cx));
        self.ping = Some(ping);
        self.subscriptions.push(cx.on_release(|this, cx| {
            if let Some(watch) = this.watch {
                disk_watch::unwatch(watch, cx);
            }
            crate::linux::give_back_after_closing(cx);
        }));
        pings
    }

    /// Watch the file and check it whenever the watcher pings. It is checked once
    /// right away too: it may have changed between being read and being watched.
    pub(super) fn follow_disk(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut pings = self.watch_file(cx);
        self.tasks.push(cx.spawn_in(window, async move |this, cx| {
            while next_ping(&mut pings).await {
                let Ok(asked) = this.update(cx, |this, cx| this.ask_disk(cx)) else {
                    break;
                };
                let Some((path, asked)) = asked else {
                    continue;
                };
                let (held, dirty) = (asked.held, asked.dirty);
                let checked = cx
                    .background_spawn(async move { outside::check_through(&path, held, dirty) })
                    .await;
                let applied = this.update_in(cx, |this, window, cx| {
                    this.on_disk(asked, checked, window, cx)
                });
                if applied.is_err() {
                    break;
                }
            }
        }));
        self.recheck_disk();
    }

    /// The paths to watch: the one the file was opened by and, if that is a symbolic
    /// link, the file it points to.
    fn watched_paths(&self) -> Vec<PathBuf> {
        let Some(place) = self.file_place() else {
            return Vec::new();
        };
        let FileName {
            identity,
            opened_by,
        } = &place.name;
        let linked = (identity != opened_by).then(|| identity.clone());
        std::iter::once(opened_by.clone()).chain(linked).collect()
    }

    /// Whether the editor holds text still being composed in an input method.
    pub fn is_composing(&self, cx: &App) -> bool {
        self.editor
            .as_ref()
            .is_some_and(|editor| editor.read(cx).is_composing())
    }

    /// The editor changed: if a check waited for a composition, it has ended.
    pub(super) fn on_editor_notify(&mut self, cx: &mut Context<Self>) {
        if self.waits_for_ime && !self.is_composing(cx) {
            self.waits_for_ime = false;
            self.recheck_disk();
        }
        // The cursor may have moved: the status line follows it.
        cx.notify();
    }

    /// Check the file again soon.
    pub(super) fn recheck_disk(&self) {
        if let Some(ping) = &self.ping {
            let _ = ping.unbounded_send(());
        }
    }

    /// What to check, unless the check must wait for a composition to end.
    fn ask_disk(&mut self, cx: &App) -> Option<(PathBuf, Asked)> {
        if self.is_composing(cx) {
            self.waits_for_ime = true;
            return None;
        }
        let opened = self.opened.as_ref().ok()?;
        let asked = Asked {
            held: opened.stamp,
            dirty: self.dirty,
            generation: self.generation,
        };
        Some((self.path()?.to_path_buf(), asked))
    }

    /// Apply a check's answer.
    fn on_disk(
        &mut self,
        asked: Asked,
        checked: Checked,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A composition began while the file was read.
        if self.is_composing(cx) {
            self.waits_for_ime = true;
            return;
        }
        // Saved, reloaded or edited while the file was read: the answer is stale.
        if asked.generation != self.generation || asked.dirty != self.dirty {
            self.recheck_disk();
            return;
        }
        // The link moved while the file was read.
        let Checked::Read { reaction, file } = checked else {
            self.recheck_disk();
            return;
        };
        self.follow_where_it_leads(file, cx);
        match self.as_page(reaction) {
            Reaction::InSync => {
                self.set_disk(DiskStatus::InSync, cx);
                self.page_shows_disk(false, window, cx);
            }
            Reaction::Reload {
                decoded,
                stamp,
                rights,
            } => self.take_from_disk(decoded, stamp, rights, window, cx),
            // The page stays as it was until the document takes the file (`write`,
            // `take_from_disk`): it would otherwise show a file the document refused.
            Reaction::Conflict => self.set_disk(DiskStatus::Changed, cx),
            Reaction::Deleted => self.set_disk(DiskStatus::Deleted, cx),
            Reaction::Unreadable(reason) => self.set_disk(DiskStatus::Unreadable(reason), cx),
        }
    }

    /// The opened path is a symbolic link that now leads to another file, or to where
    /// one is yet to be: the document is that file from now on, for finding it open and
    /// for watching. It is checked again, as it may have changed before it was watched.
    pub(super) fn follow_where_it_leads(&mut self, leads: Option<PathBuf>, cx: &mut Context<Self>) {
        let (Some(leads), Place::File(place)) = (leads, &mut self.place) else {
            return;
        };
        if leads == place.name.identity {
            return;
        }
        place.name.identity = leads;
        self.watch_new_place(cx);
    }

    /// Watch the file the document has come to be, in place of the former one.
    pub(super) fn watch_new_place(&mut self, cx: &mut Context<Self>) {
        if let Some(watch) = self.watch {
            disk_watch::rewatch(watch, self.watched_paths(), cx);
        }
        self.recheck_disk();
    }

    /// A document refuses to take a file it may not hold (`may_hold`): an HTML document
    /// would serve it as a page. Marks are kept as they are.
    fn as_page(&self, reaction: Reaction) -> Reaction {
        match reaction {
            Reaction::InSync | Reaction::Reload { .. }
                if self.page.is_some()
                    && self.file().is_some_and(|file| !may_hold(self.kind, file)) =>
            {
                Reaction::Unreadable("HTML として表示できないリンク先です".into())
            }
            reaction => reaction,
        }
    }

    /// The document took the file as it is on disk; the page is to show it too. A page
    /// made from another file (the link has moved on) is made again: it is served from
    /// the file's folder under the file's name. Otherwise it is reloaded if `reload`.
    pub(super) fn page_shows_disk(
        &mut self,
        reload: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(_), Some(page)) = (&self.webview, self.page.clone()) else {
            return;
        };
        // The page of an SVG is given nothing but its text, whatever file that is from.
        let file = self.file().filter(|_| self.kind == FileKind::Html);
        if let Some(file) = file.filter(|file| self.preview_from.as_deref() != Some(*file)) {
            let file = file.to_path_buf();
            match html::build(&file, page, cx.theme().mode.is_dark(), window, cx) {
                Ok(preview) => {
                    self.show_preview(preview, window, cx);
                    self.preview_from = Some(file);
                    self.html_stale = false;
                    self.refresh_webview(cx);
                    cx.notify();
                    return;
                }
                // Tried again the next time the document takes the file.
                Err(error) => {
                    let error = told::line(&format!("{error:#}"));
                    eprintln!("cannot show the page the link now leads to: {error}");
                }
            }
        }
        if reload {
            self.html_stale = true;
            self.refresh_webview(cx);
        }
    }

    /// The file on disk now matches the document (it was saved or read).
    pub(super) fn now_in_sync(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        self.set_disk(DiskStatus::InSync, cx);
    }

    pub(super) fn set_disk(&mut self, status: DiskStatus, cx: &mut Context<Self>) {
        if self.disk != status {
            self.disk = status;
            cx.emit(DocumentEvent::Changed);
            cx.notify();
        }
    }

    fn take_from_disk(
        &mut self,
        decoded: Decoded,
        stamp: Stamp,
        rights: Option<Rights>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = decoded.text;
        if let Some(page) = self.page.as_ref().filter(|_| self.kind != FileKind::Svg) {
            page.set(document::encode(&text, decoded.format));
        }
        self.has_read_its_file();
        if let Ok(opened) = &mut self.opened {
            *opened = Opened {
                text: text.clone(),
                format: decoded.format,
                stamp,
                rights,
                file: opened.file.take(),
                may_be_beside: opened.may_be_beside,
            };
        }
        self.show_text(text, window, cx);
        self.refresh_counts(cx);
        self.now_in_sync(cx);
    }

    /// Show `text` in place of what the document shows, keeping the cursor on its line
    /// and column and the views where they were scrolled to.
    fn show_text(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(editor) = &self.editor {
            let colors = self.colors;
            self.colors = editor.update(cx, |editor, cx| {
                // First, so that a text that is now too large is not parsed.
                let colors = colors.map(|colors| colors.resized(text.len(), editor, cx));
                let old = editor.value();
                let cursor = outside::carry(&old, editor.cursor(), &text);
                let scroll = editor.scroll_offset();
                editor.set_value(text.clone(), window, cx);
                editor.set_selected_range(cursor..cursor, cx);
                editor.set_scroll_offset(scroll, cx);
                colors
            });
            // Setting the value sends no change event.
            self.text_changed();
        }
        if let Some(text_view) = &self.text_view {
            text_view.update(cx, |text_view, cx| text_view.set_text(&text, cx));
        }
        self.shown_text_changed(cx);
        self.draw_svg_of(&text);
        self.page_shows_disk(true, window, cx);
        cx.notify();
    }

    /// From the overwrite question: drop the edits and show the file as it is now.
    pub(super) fn discard_and_reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((path, asked)) = self.ask_disk(cx) else {
            return;
        };
        // A link that keeps moving is not read: there is no telling what it shows.
        let read =
            (0..READ_TRIES).find_map(|_| match outside::check_through(&path, asked.held, false) {
                Checked::Read { reaction, file } => Some((reaction, file)),
                Checked::Moved => None,
            });
        let Some((reaction, file)) = read else {
            self.report(
                "リンク先が変わり続けているため、読み直せません。",
                window,
                cx,
            );
            return;
        };
        self.follow_where_it_leads(file, cx);
        match self.as_page(reaction) {
            Reaction::Reload {
                decoded,
                stamp,
                rights,
            } => self.take_from_disk(decoded, stamp, rights, window, cx),
            // Back as it was: dropping the edits is all there is to do.
            Reaction::InSync => {
                self.has_read_its_file();
                if let Ok(opened) = &self.opened {
                    let text = opened.text.clone();
                    self.show_text(text, window, cx);
                }
                self.now_in_sync(cx);
            }
            Reaction::Deleted => {
                self.set_disk(DiskStatus::Deleted, cx);
                self.report("ファイルが削除されたので、読み直せません。", window, cx);
                return;
            }
            Reaction::Unreadable(reason) => {
                self.report(&format!("読み直せません: {reason}"), window, cx);
                self.set_disk(DiskStatus::Unreadable(reason), cx);
                return;
            }
            // Not given for an unedited check; treated as the mark it would be.
            Reaction::Conflict => {
                self.set_disk(DiskStatus::Changed, cx);
                return;
            }
        }
        self.set_dirty(false, window, cx);
    }
}
