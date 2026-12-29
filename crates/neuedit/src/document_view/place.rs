//! Which file a document is.

use std::path::{Path, PathBuf};

use ne_core::disk;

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

/// The file a document is: read, watched and saved to.
#[derive(Clone)]
pub(super) struct Place {
    /// As the file was named: it is read and saved by this, wherever a link leads by then.
    pub path: PathBuf,
    /// To find the document by. Its identity follows a symbolic link that comes to lead
    /// elsewhere.
    pub name: FileName,
}

impl Place {
    pub fn of(path: PathBuf) -> Self {
        let name = FileName::of(&path);
        Self { path, name }
    }

    /// The file it leads to.
    pub fn file(&self) -> &Path {
        &self.name.identity
    }
}
