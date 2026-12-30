//! Which file a document is.

use std::path::{Path, PathBuf};

use ne_core::{disk, untitled};

use super::{DocumentView, may_hold};

/// How a path names a file, to find the file's document if it is open.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FileName {
    /// The file it leads to (`disk::identity`).
    pub identity: PathBuf,
    /// The path itself, made absolute.
    pub opened_by: PathBuf,
}

impl FileName {
    pub fn of(path: &Path) -> Self {
        Self {
            identity: disk::identity(path),
            opened_by: std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf()),
        }
    }
}

pub fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Which file a document is, if it is one yet.
#[derive(Clone)]
pub(super) enum Place {
    File(FilePlace),
    Untitled(Untitled),
}

/// The file a document is: read, watched and saved to.
#[derive(Clone)]
pub(super) struct FilePlace {
    /// As the file was named: it is read and saved by this, wherever a link leads by then.
    pub path: PathBuf,
    /// To find the document by. Its identity follows a symbolic link that comes to lead
    /// elsewhere.
    pub name: FileName,
}

/// What an untitled document has in place of a file.
#[derive(Clone)]
pub struct Untitled {
    /// Which of them it is (`untitled::label`).
    pub number: usize,
    /// Where to offer to save it.
    pub folder: Option<PathBuf>,
}

impl FilePlace {
    pub fn of(path: PathBuf) -> Self {
        let name = FileName::of(&path);
        Self { path, name }
    }

    /// The file it leads to.
    pub fn file(&self) -> &Path {
        &self.name.identity
    }
}

impl DocumentView {
    pub(super) fn file_place(&self) -> Option<&FilePlace> {
        match &self.place {
            Place::File(place) => Some(place),
            Place::Untitled(_) => None,
        }
    }

    /// The path its file was named by, if it has one.
    pub fn path(&self) -> Option<&Path> {
        self.file_place().map(|place| place.path.as_path())
    }

    /// The file its path leads to.
    pub(super) fn file(&self) -> Option<&Path> {
        self.file_place().map(FilePlace::file)
    }

    /// What the document is called in its tab, and in questions about it.
    pub fn name(&self) -> String {
        match &self.place {
            Place::File(place) => file_name(&place.path),
            Place::Untitled(untitled) => untitled::label(untitled.number),
        }
    }

    /// The number of an untitled document.
    pub fn number(&self) -> Option<usize> {
        match &self.place {
            Place::File(_) => None,
            Place::Untitled(untitled) => Some(untitled.number),
        }
    }

    /// The folder to offer for saving, and for documents made after this one.
    pub fn folder(&self) -> Option<PathBuf> {
        match &self.place {
            Place::File(place) => place.name.opened_by.parent().map(Path::to_path_buf),
            Place::Untitled(untitled) => untitled.folder.clone(),
        }
    }

    /// Whether this document was opened by the path `name` was given as. This counts on
    /// its own for a link that moved on before the watch told this document.
    pub fn opened_as(&self, name: &FileName) -> bool {
        self.file_place()
            .is_some_and(|place| place.name.opened_by == name.opened_by)
    }

    /// Whether this document's path leads to the file `name` leads to, now: a link may have moved
    /// before the watch told this document.
    pub fn leads_to(&self, name: &FileName) -> bool {
        self.path().is_some_and(|path| {
            let file = disk::identity(path);
            file == name.identity && may_hold(self.kind, &file)
        })
    }

    /// Whether this document is the file `name` leads to, and can show it. Two documents
    /// can be: a link may come to lead to a file open in another tab. An HTML document
    /// whose link leads to a file it may not show (`serve::may_be_page`) only follows
    /// that file, waiting for the link to come back; named, the file opens on its own. The
    /// document is still the file it was read from, if its link has moved on since.
    pub fn is_file(&self, name: &FileName) -> bool {
        let leads_there = self
            .file()
            .is_some_and(|file| file == name.identity && may_hold(self.kind, file));
        leads_there || self.holds(name)
    }
}
