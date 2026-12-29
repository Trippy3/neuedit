//! Saving a document where the user says: one that has no file yet, or one under another name.
//! From then on it is that file. The editor stays as it is, with its cursor and its undo
//! history; what the file is, and so how it can be shown, follows its new name.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use gpui_kit::*;
use ne_core::access::Access;
use ne_core::disk::{self, Expected, SaveError, There};
use ne_core::kind::{FileKind, Mode};
use ne_core::{document, untitled};

use super::place::{FilePlace, Place};
use super::{DocumentEvent, DocumentView, FileName, may_hold, save};
use crate::actions::SaveAs;
use crate::workspace;

const NO_DIALOG: &str = "保存先を選ぶ画面を開けませんでした。";
const MOVED: &str = "保存先のリンクが別のファイルを指すようになりました。もう一度保存してください";

impl DocumentView {
    /// Whether the document can be saved under another name: a picture has no text to save.
    pub fn can_save_as(&self) -> bool {
        self.kind != FileKind::Picture && self.opened.is_ok()
    }

    pub(crate) fn save_as(&mut self, _: &SaveAs, window: &mut Window, cx: &mut Context<Self>) {
        self.save_elsewhere(window, cx).detach();
    }

    /// Ask where to save the document, and save it there. Resolves to whether that was done.
    pub(super) fn save_elsewhere(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<bool> {
        // Text being composed is no edit yet (`save`).
        let composing = cfg!(target_os = "macos") && self.is_composing(cx);
        if self.choosing_place || composing || !self.can_save_as() {
            return Task::ready(false);
        }
        self.choosing_place = true;
        let asked = SystemTime::now();
        let home = || std::env::var_os("HOME").map(PathBuf::from);
        let folder = self.folder().filter(|folder| folder.is_dir()).or_else(home);
        let answer = cx.prompt_for_new_path(
            &folder.unwrap_or_else(|| PathBuf::from("/")),
            Some(&self.name_to_offer(cx)),
        );
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let chosen = this.update_in(cx, |this, window, cx| {
                this.choosing_place = false;
                match answer {
                    Ok(Ok(chosen)) => return chosen,
                    Ok(Err(error)) => eprintln!("cannot ask where to save: {error:#}"),
                    Err(_) => eprintln!("the dialog to choose where to save gave no answer"),
                }
                this.report(NO_DIALOG, window, cx);
                None
            });
            match chosen {
                Ok(Some(path)) => Self::save_at(&this, path, asked, cx).await,
                _ => false,
            }
        })
    }

    fn name_to_offer(&self, cx: &App) -> String {
        match self.kind {
            _ if self.path().is_some() => self.name(),
            FileKind::Markdown => {
                untitled::markdown_name(&self.current_text(cx).unwrap_or_default())
            }
            _ => untitled::text_name(),
        }
    }

    /// Save the document as the file `path`, which the user chose in a dialog that opened at
    /// `asked`.
    async fn save_at(
        this: &WeakEntity<Self>,
        path: PathBuf,
        asked: SystemTime,
        cx: &mut AsyncWindowContext,
    ) -> bool {
        let name = FileName::of(&path);
        let refused = cx.update(|window, cx| Self::refuse_open_file(this, &name, window, cx));
        if refused.unwrap_or(true) {
            return false;
        }
        // By where its path leads now: that is where it would be written to.
        let own = this.read_with(cx, |this, _| this.leads_to(&name));
        if own.unwrap_or(false) {
            let saved = this.update_in(cx, |this, window, cx| {
                if let Some(expected) = this.expected_on_disk() {
                    this.save_expecting(expected, window, cx);
                }
                !this.dirty
            });
            return saved.unwrap_or(false);
        }
        let there = match disk::look(&path) {
            Ok(there) => there,
            Err(error) => {
                let _ = this.update_in(cx, |this, window, cx| {
                    this.report(&SaveError::Io(error).to_string(), window, cx);
                });
                return false;
            }
        };
        if let Some(there) = &there
            && !was_agreed_to(there, asked)
        {
            let replace = this.update_in(cx, |this, window, cx| {
                this.confirm_replacing(&path, window, cx)
            });
            let replace = match replace {
                Ok(answer) => answer.await,
                Err(_) => false,
            };
            if !replace {
                return false;
            }
        }
        let expected = there.map_or(Expected::Missing, |there| Expected::Unchanged(there.stamp));
        let saved = cx.update(|window, cx| {
            // It may have been opened while the question above waited.
            if Self::refuse_open_file(this, &name, window, cx) {
                return false;
            }
            let saved = this.update(cx, |this, cx| {
                let saved = this.become_file(path, &name, expected, window, cx);
                if let Err(error) = &saved {
                    this.report(&save::save_error_message(error), window, cx);
                }
                saved.is_ok()
            });
            saved.unwrap_or(false)
        });
        saved.unwrap_or(false)
    }

    /// Say so and return `true` if the file `name` is open in another tab: two tabs would then
    /// hold the same file, each with its own text. Not to be called from within a document
    /// (`is_open_beside`).
    fn refuse_open_file(
        this: &WeakEntity<Self>,
        name: &FileName,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        if !workspace::is_open_beside(this.entity_id(), name, cx) {
            return false;
        }
        let message = format!(
            "{} は別のタブで開いているので、そこには保存できません。別の名前で保存するか、そのタブを閉じてからやり直してください。",
            super::file_name(&name.opened_by)
        );
        let _ = this.update(cx, |this, cx| this.report(&message, window, cx));
        true
    }

    fn confirm_replacing(
        &mut self,
        path: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<bool> {
        let message = format!(
            "{} はすでにあります。置き換えますか？",
            super::file_name(path)
        );
        let answers = [
            PromptButton::new("置き換える"),
            PromptButton::cancel("キャンセル"),
        ];
        let detail = "今のファイルの内容は失われます。";
        let level = PromptLevel::Warning;
        let answer = self.ask(level, &message, Some(detail), &answers, window, cx);
        cx.spawn(async move |_, _| answer.await == Some(0))
    }

    /// Write the text to the file `path`, if that still is the one `name` tells, and be that
    /// file from now on.
    fn become_file(
        &mut self,
        path: PathBuf,
        name: &FileName,
        expected: Expected,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), SaveError> {
        let not_open = || SaveError::Io(std::io::Error::other("ファイルを開けていません"));
        let text = self.current_text(cx).ok_or_else(not_open)?;
        let opened = self.opened.as_ref().map_err(|_| not_open())?;
        let format = opened.format;
        let bytes = document::encode(&text, format);
        let kind = kind_as(&path, &bytes);
        let access = self
            .path()
            .map_or(Access::Usual, |path| Access::NoWiderThan {
                read: opened.rights.as_ref(),
                path,
            });
        let moved = Cell::new(false);
        let may_be = |file: &Path| {
            moved.set(disk::identity(file) != name.identity);
            !moved.get() && may_hold(kind, file)
        };
        let saved = disk::save_new(&path, &bytes, expected, access, may_be);
        let saved = saved.map_err(|error| match moved.get() {
            true => SaveError::Io(std::io::Error::other(MOVED)),
            false => error,
        })?;
        self.opened = Ok(super::Opened {
            text,
            format,
            stamp: saved.stamp,
            rights: saved.rights,
        });
        self.place = Place::File(FilePlace::of(path));
        self.recolor(cx);
        if kind == self.kind {
            self.page_is_of(bytes);
            self.page_shows_disk(true, window, cx);
        } else {
            self.become_kind(kind, window, cx);
        }
        self.refresh_counts(cx);
        self.now_in_sync(cx);
        if self.watch.is_some() {
            self.watch_new_place(cx);
        } else {
            self.follow_disk(window, cx);
        }
        self.set_dirty(false, window, cx);
        Ok(())
    }

    /// Show the document as one of `kind`. Its source stays as it is.
    fn become_kind(&mut self, kind: FileKind, window: &mut Window, cx: &mut Context<Self>) {
        self.kind = kind;
        self.set_text_view(None, cx);
        self.shelf = None;
        self.webview = None;
        self.page = None;
        self.page_loads = None;
        self.html_url = None;
        self.preview_from = None;
        self.drawing = None;
        self.html_stale = false;
        self.show_as_kind(window, cx);
        if !kind.renderable() && self.mode == Mode::View {
            self.mode = Mode::Source;
            self.ensure_editor(window, cx);
            if self.active {
                self.focus_editor(window, cx);
            }
        }
        self.refresh_webview(cx);
        cx.emit(DocumentEvent::Changed);
    }
}

/// Whether the dialog that opened at `asked` has asked about replacing the file that is `there`.
/// It cannot have shown one that came or changed since. On macOS, GPUI may give another name
/// than the one that was asked about: it takes off an ending that a bug of the system adds.
fn was_agreed_to(there: &There, asked: SystemTime) -> bool {
    !cfg!(target_os = "macos") && there.changed < asked
}

/// What a file named `path` that holds the text `bytes` is.
fn kind_as(path: &Path, bytes: &[u8]) -> FileKind {
    match FileKind::of(path, bytes, true) {
        // By its name alone, as it is empty.
        FileKind::Picture => FileKind::Text,
        kind => kind,
    }
}

#[cfg(test)]
mod tests {
    // Not all: GPUI has a `test` of its own.
    use super::{FileKind, Path, kind_as};

    #[test]
    fn text_is_never_saved_as_a_picture() {
        for (path, kind) in [
            ("a.md", FileKind::Markdown),
            ("a.html", FileKind::Html),
            ("a.svg", FileKind::Svg),
            ("a", FileKind::Text),
            ("a.png", FileKind::Text),
        ] {
            for text in ["", "x"] {
                assert_eq!(
                    kind_as(Path::new(path), text.as_bytes()),
                    kind,
                    "{path} {text:?}"
                );
            }
        }
    }
}
