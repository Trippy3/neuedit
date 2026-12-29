//! Which file a save writes.
//!
//! A document is named by a path, and a link on it may come to lead to another file. That one
//! can hold the very same, so what it holds does not tell. The document keeps the file that its
//! text was read from or last saved to (`Opened::file`), and no other is written before the
//! user has agreed to it, and never one that is open in another tab.

use std::cell::Cell;
use std::path::{Path, PathBuf};

use gpui_kit::*;
use ne_core::access::Access;
use ne_core::disk::{self, Expected, SaveError, Saved};
use ne_core::kind::FileKind;

use super::place::FileName;
use super::{DocumentView, file_name, may_hold};
use crate::workspace;

const MOVED: &str = "保存先のリンクが別のファイルを指すようになりました。もう一度保存してください";

/// Write `bytes` to `path`, if it leads to `file` then, which a document of `kind` may hold.
pub(super) fn write(
    path: &Path,
    file: &Path,
    kind: FileKind,
    bytes: &[u8],
    expected: Expected,
    access: Access,
) -> Result<Saved, SaveError> {
    let moved = Cell::new(false);
    // Asked about the file the save writes, wherever a link leads by now.
    let may_replace = |written: &Path| {
        moved.set(disk::identity(written) != file && may_hold(kind, written));
        !moved.get() && may_hold(kind, written)
    };
    disk::save_new(path, bytes, expected, access, may_replace).map_err(|error| match moved.get() {
        true => SaveError::Io(std::io::Error::other(MOVED)),
        false => error,
    })
}

/// What is to become of a save (`DocumentView::agree_on_file`).
pub(super) enum Agreed {
    /// Nothing is saved, and the edits stay.
    Stays,
    /// To the file as the document knows it.
    AsKnown,
    /// Over what the user was told is there.
    Over(Expected),
    /// The edits are dropped instead.
    Discard,
}

/// A file that a document's path has come to lead to.
struct Elsewhere {
    file: PathBuf,
    /// The document has read it, unedited as it was then.
    read: bool,
}

impl DocumentView {
    /// The file its path leads to now, if that is not the one it may be saved to. One it may not
    /// hold is not asked about: the save refuses it.
    fn elsewhere(&self) -> Option<Elsewhere> {
        let file = disk::identity(self.path()?);
        let own = self.opened.as_ref().ok()?.file.as_ref();
        let other = own != Some(&file) && may_hold(self.kind, &file);
        other.then(|| Elsewhere {
            file,
            read: own.is_none(),
        })
    }

    pub(super) fn leads_elsewhere(&self) -> bool {
        self.elsewhere().is_some()
    }

    /// Whether the text was read from the file `name` leads to, or last saved to it.
    pub(super) fn holds(&self, name: &FileName) -> bool {
        let file = self
            .opened
            .as_ref()
            .ok()
            .and_then(|opened| opened.file.as_ref());
        file == Some(&name.identity)
    }

    /// The document has taken in the file its path leads to now. Whether that is open in another
    /// tab is looked at when it is to be saved.
    pub(super) fn has_read_its_file(&mut self) {
        let same = self.file()
            == self
                .opened
                .as_ref()
                .ok()
                .and_then(|own| own.file.as_deref());
        if !same && let Ok(opened) = &mut self.opened {
            opened.file = None;
        }
    }

    /// Before a save, if the document's path leads elsewhere by now: whether it is saved there. It
    /// is not if that file is open in another tab, which is said. Else the user is asked, unless
    /// the document shows that file already.
    pub(super) async fn agree_on_file(
        this: &WeakEntity<Self>,
        cx: &mut AsyncWindowContext,
    ) -> Agreed {
        let mut agreed = None;
        loop {
            let Ok(elsewhere) = this.read_with(cx, |this, _| this.elsewhere()) else {
                return Agreed::Stays;
            };
            let Some(Elsewhere { file, read }) = elsewhere else {
                return Agreed::AsKnown;
            };
            let name = FileName::of(&file);
            let refused = cx.update(|window, cx| Self::refuse_open_file(this, &name, window, cx));
            if refused.unwrap_or(true) {
                return Agreed::Stays;
            }
            let over = match agreed.take() {
                Some((agreed, expected)) if agreed == file => Agreed::Over(expected),
                _ if read => Agreed::AsKnown,
                _ => {
                    match Self::ask_to_overwrite(this, &file, cx).await {
                        // It may lead elsewhere again since, or the file have been opened.
                        Agreed::Over(expected) => agreed = Some((file, expected)),
                        otherwise => return otherwise,
                    }
                    continue;
                }
            };
            let _ = this.update(cx, |this, _| {
                if let Ok(opened) = &mut this.opened {
                    opened.file = Some(file);
                }
            });
            return over;
        }
    }

    async fn ask_to_overwrite(
        this: &WeakEntity<Self>,
        file: &Path,
        cx: &mut AsyncWindowContext,
    ) -> Agreed {
        let there = disk::look(file);
        let asked = this.update_in(cx, |this, window, cx| match there {
            Ok(there) => {
                let expected =
                    there.map_or(Expected::Missing, |there| Expected::Unchanged(there.stamp));
                Some((expected, this.ask_about_file(file, window, cx)))
            }
            Err(error) => {
                this.report_over_tab(&SaveError::Io(error).to_string(), window, cx);
                None
            }
        });
        let Ok(Some((expected, answer))) = asked else {
            return Agreed::Stays;
        };
        match answer.await {
            Some(0) => Agreed::Over(expected),
            Some(1) => Agreed::Discard,
            _ => Agreed::Stays,
        }
    }

    /// The answers are those of the question about a file that another program changed.
    fn ask_about_file(
        &mut self,
        file: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<Option<usize>> {
        let message = format!(
            "{} のリンク先が {} に変わりました。上書きしますか？",
            self.name(),
            file_name(file)
        );
        let detail = format!(
            "{}\n\n上書きすると、このファイルの今の内容は失われます。編集を破棄すると、未保存の編集は失われます。",
            file.display()
        );
        let answers = [
            PromptButton::new("上書き"),
            PromptButton::new("編集を破棄"),
            PromptButton::cancel("キャンセル"),
        ];
        let level = PromptLevel::Warning;
        self.ask_over_tab(level, &message, Some(&detail), &answers, window, cx)
    }

    /// Say so and return `true` if the file `name` is open in another tab: two tabs would then
    /// hold the same file, each with its own text. Not to be called from within a workspace
    /// (`is_open_beside`).
    pub(super) fn refuse_open_file(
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
            file_name(&name.opened_by)
        );
        let _ = this.update(cx, |this, cx| this.report_over_tab(&message, window, cx));
        true
    }
}
