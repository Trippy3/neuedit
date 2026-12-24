//! The files under a folder, as the folder pane shows them.
//!
//! A folder is read when it is first shown, by whoever holds the tree: it asks for the
//! folders to read ([`FolderTree::take_wanted`]) and hands in what it read, however much
//! later. What was read for an older question is dropped. As nothing below a closed folder
//! is read, a link that leads back up costs nothing.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};

use crate::disk::{OpenSize, classify};

/// How much of a file is read to see whether it is text.
const HEAD: usize = 8 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum EntryKind {
    /// Also a link to one.
    Folder,
    File,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: OsString,
    pub kind: EntryKind,
}

/// What `folder` holds: folders first, then by name as people sort (`2.md` before `10.md`,
/// upper and lower case together). Nothing is left out.
pub fn read_folder(folder: &Path) -> io::Result<Vec<Entry>> {
    let mut entries = Vec::new();
    for entry in std::fs::read_dir(folder)? {
        let entry = entry?;
        let is_folder = entry.file_type().is_ok_and(|kind| {
            kind.is_dir()
                || (kind.is_symlink() && entry.path().metadata().is_ok_and(|to| to.is_dir()))
        });
        let kind = if is_folder {
            EntryKind::Folder
        } else {
            EntryKind::File
        };
        let name = entry.file_name();
        let key = name.to_string_lossy().to_lowercase();
        entries.push((kind, key, name));
    }
    entries.sort_by(|a, b| {
        (a.0.cmp(&b.0))
            .then_with(|| by_name(&a.1, &b.1))
            .then_with(|| a.2.cmp(&b.2))
    });
    Ok(entries
        .into_iter()
        .map(|(kind, _, name)| Entry { name, kind })
        .collect())
}

/// Compare names, runs of digits by their value.
fn by_name(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a, b);
    loop {
        let (digits_a, digits_b) = (leading_digits(a), leading_digits(b));
        if !digits_a.is_empty() && !digits_b.is_empty() {
            let (value_a, value_b) = (
                digits_a.trim_start_matches('0'),
                digits_b.trim_start_matches('0'),
            );
            let order = (value_a.len().cmp(&value_b.len())).then_with(|| value_a.cmp(value_b));
            if order != Ordering::Equal {
                return order;
            }
            (a, b) = (&a[digits_a.len()..], &b[digits_b.len()..]);
            continue;
        }
        let (mut rest_a, mut rest_b) = (a.chars(), b.chars());
        match (rest_a.next(), rest_b.next()) {
            (Some(one), Some(other)) if one == other => (a, b) = (rest_a.as_str(), rest_b.as_str()),
            (one, other) => return one.cmp(&other),
        }
    }
}

fn leading_digits(text: &str) -> &str {
    let end = text
        .find(|character: char| !character.is_ascii_digit())
        .unwrap_or(text.len());
    &text[..end]
}

/// Whether Neu Edit can open `path`: a file that is not too large and, by its first part,
/// UTF-8. It may still turn out not to be, further on.
pub fn can_open(path: &Path) -> bool {
    // Asked before opening: opening a pipe would wait for its other end.
    let is_fit = path
        .metadata()
        .is_ok_and(|file| file.is_file() && classify(file.len()) != OpenSize::Large);
    if !is_fit {
        return false;
    }
    let mut head = Vec::with_capacity(HEAD);
    let read =
        std::fs::File::open(path).and_then(|file| file.take(HEAD as u64).read_to_end(&mut head));
    if read.is_err() {
        return false;
    }
    match std::str::from_utf8(&head) {
        Ok(_) => true,
        // Cut off within a character: only where the part ends, not the file.
        Err(error) => error.error_len().is_none() && head.len() == HEAD,
    }
}

/// A folder to read. Handed back with what it holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wanted {
    pub folder: PathBuf,
    turn: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// How many folders below the root's own entries.
    pub depth: usize,
    pub item: Item,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    Folder {
        path: PathBuf,
        open: bool,
    },
    File {
        path: PathBuf,
    },
    /// In place of a folder's entries: it has none, or could not be read.
    Empty,
    Unreadable,
}

impl Item {
    pub fn path(&self) -> Option<&Path> {
        match self {
            Item::Folder { path, .. } | Item::File { path } => Some(path),
            Item::Empty | Item::Unreadable => None,
        }
    }
}

#[derive(Default)]
struct Folder {
    /// `None` until it was read.
    read: Option<Result<Vec<Entry>, ()>>,
    /// The question whose answer is awaited.
    asked: Option<u64>,
    /// It may have changed since it was read or asked for.
    stale: bool,
}

#[derive(Default)]
pub struct FolderTree {
    root: PathBuf,
    open: HashSet<PathBuf>,
    folders: HashMap<PathBuf, Folder>,
    turn: u64,
}

impl FolderTree {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            ..Self::default()
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Show the folder above the root, with the root open in it. False at the top.
    pub fn go_up(&mut self) -> bool {
        let Some(parent) = self.root.parent().map(Path::to_path_buf) else {
            return false;
        };
        let old = std::mem::replace(&mut self.root, parent);
        self.open.insert(old);
        true
    }

    /// Open the folders that lead to `path`. If it is not under the root, the folder it is
    /// in becomes the root.
    pub fn reveal(&mut self, path: &Path) {
        let Some(folder) = path.parent() else {
            return;
        };
        if !folder.starts_with(&self.root) {
            self.root = folder.to_path_buf();
            return;
        }
        let root = self.root.clone();
        for above in folder.ancestors().take_while(|above| *above != root) {
            self.open(above);
        }
    }

    pub fn toggle(&mut self, folder: &Path) {
        if !self.open.remove(folder) {
            self.open(folder);
        }
    }

    pub fn open(&mut self, folder: &Path) {
        if self.open.insert(folder.to_path_buf())
            && let Some(folder) = self.folders.get_mut(folder)
        {
            // Closed folders are not watched.
            folder.stale = true;
        }
    }

    pub fn close(&mut self, folder: &Path) {
        self.open.remove(folder);
    }

    /// Something changed in the folders shown, or may have: read them again. Until then
    /// they are shown as they were.
    pub fn refresh(&mut self) {
        for path in self.shown_folders() {
            if let Some(folder) = self.folders.get_mut(&path) {
                folder.stale = true;
            }
        }
    }

    /// The folders whose entries are shown, the root first: the ones to watch.
    pub fn shown_folders(&self) -> Vec<PathBuf> {
        let mut shown = Vec::new();
        self.add_shown(&self.root, &mut shown);
        shown
    }

    fn add_shown(&self, folder: &Path, shown: &mut Vec<PathBuf>) {
        shown.push(folder.to_path_buf());
        let read = self
            .folders
            .get(folder)
            .and_then(|folder| folder.read.as_ref());
        let Some(Ok(entries)) = read else {
            return;
        };
        // The folders come first.
        let folders = entries
            .iter()
            .take_while(|entry| entry.kind == EntryKind::Folder);
        for entry in folders {
            let path = folder.join(&entry.name);
            if self.open.contains(&path) {
                self.add_shown(&path, shown);
            }
        }
    }

    /// The folders shown that are to be read now. Each is given once.
    pub fn take_wanted(&mut self) -> Vec<Wanted> {
        let mut wanted = Vec::new();
        for path in self.shown_folders() {
            let folder = self.folders.entry(path.clone()).or_default();
            let unread = folder.read.is_none() && folder.asked.is_none();
            if !unread && !folder.stale {
                continue;
            }
            self.turn += 1;
            folder.asked = Some(self.turn);
            folder.stale = false;
            wanted.push(Wanted {
                folder: path,
                turn: self.turn,
            });
        }
        wanted
    }

    /// What was read for `wanted`. False if it was asked again meanwhile, and this is
    /// dropped.
    pub fn take_read(&mut self, wanted: &Wanted, read: io::Result<Vec<Entry>>) -> bool {
        let Some(folder) = self.folders.get_mut(&wanted.folder) else {
            return false;
        };
        if folder.asked != Some(wanted.turn) {
            return false;
        }
        folder.asked = None;
        folder.read = Some(read.map_err(|_| ()));
        true
    }

    /// What is shown, from the top down.
    pub fn rows(&self) -> Vec<Row> {
        let mut rows = Vec::new();
        self.add_rows(&self.root, 0, &mut rows);
        rows
    }

    fn add_rows(&self, folder: &Path, depth: usize, rows: &mut Vec<Row>) {
        let entries = match self
            .folders
            .get(folder)
            .and_then(|folder| folder.read.as_ref())
        {
            None => return,
            Some(Ok(entries)) if !entries.is_empty() => entries,
            Some(read) => {
                let item = match read {
                    Ok(_) => Item::Empty,
                    Err(()) => Item::Unreadable,
                };
                rows.push(Row { depth, item });
                return;
            }
        };
        for entry in entries {
            let path = folder.join(&entry.name);
            match entry.kind {
                EntryKind::File => rows.push(Row {
                    depth,
                    item: Item::File { path },
                }),
                EntryKind::Folder => {
                    let open = self.open.contains(&path);
                    rows.push(Row {
                        depth,
                        item: Item::Folder {
                            path: path.clone(),
                            open,
                        },
                    });
                    if open {
                        self.add_rows(&path, depth + 1, rows);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::disk::LARGE_FILE_BYTES;

    fn entry(name: &str, kind: EntryKind) -> Entry {
        Entry {
            name: name.into(),
            kind,
        }
    }

    /// Read all that is wanted, until nothing is.
    fn read_all(tree: &mut FolderTree) -> Vec<PathBuf> {
        let mut read = Vec::new();
        loop {
            let wanted = tree.take_wanted();
            if wanted.is_empty() {
                return read;
            }
            for wanted in wanted {
                assert!(tree.take_read(&wanted, read_folder(&wanted.folder)));
                read.push(wanted.folder);
            }
        }
    }

    /// The rows as "  name", folders with a slash.
    fn shown(tree: &FolderTree) -> Vec<String> {
        let name = |path: &Path| path.file_name().unwrap().to_string_lossy().into_owned();
        tree.rows()
            .iter()
            .map(|row| {
                let text = match &row.item {
                    Item::Folder { path, .. } => name(path) + "/",
                    Item::File { path } => name(path),
                    Item::Empty => "(empty)".into(),
                    Item::Unreadable => "(unreadable)".into(),
                };
                "  ".repeat(row.depth) + &text
            })
            .collect()
    }

    fn project() -> tempfile::TempDir {
        let folder = tempfile::tempdir().unwrap();
        for sub in ["docs/reports", ".git", "empty"] {
            fs::create_dir_all(folder.path().join(sub)).unwrap();
        }
        for file in ["README.md", ".env", "docs/design.md", "docs/reports/1.html"] {
            fs::write(folder.path().join(file), "x").unwrap();
        }
        folder
    }

    #[test]
    fn everything_is_listed_folders_first_and_numbers_by_value() {
        let folder = tempfile::tempdir().unwrap();
        for name in ["10.md", "2.md", "b.txt", "A.txt", ".env", "02.md"] {
            fs::write(folder.path().join(name), "").unwrap();
        }
        fs::create_dir(folder.path().join(".git")).unwrap();
        fs::create_dir(folder.path().join("z")).unwrap();
        let names: Vec<_> = read_folder(folder.path())
            .unwrap()
            .into_iter()
            .map(|entry| entry.name.into_string().unwrap())
            .collect();
        assert_eq!(
            names,
            [
                ".git", "z", ".env", "02.md", "2.md", "10.md", "A.txt", "b.txt"
            ]
        );
    }

    #[test]
    fn a_folder_is_read_when_it_is_opened() {
        let folder = project();
        let root = folder.path();
        let mut tree = FolderTree::new(root.to_path_buf());
        assert_eq!(shown(&tree), Vec::<String>::new());
        assert_eq!(read_all(&mut tree), [root]);
        assert_eq!(
            shown(&tree),
            [".git/", "docs/", "empty/", ".env", "README.md"]
        );
        tree.toggle(&root.join("docs"));
        assert_eq!(read_all(&mut tree), [root.join("docs")]);
        tree.toggle(&root.join("empty"));
        read_all(&mut tree);
        assert_eq!(
            shown(&tree),
            [
                ".git/",
                "docs/",
                "  reports/",
                "  design.md",
                "empty/",
                "  (empty)",
                ".env",
                "README.md"
            ]
        );
        assert_eq!(
            tree.shown_folders(),
            [root.to_path_buf(), root.join("docs"), root.join("empty")]
        );
    }

    #[test]
    fn a_folder_opened_again_shows_what_it_had_and_is_read_again() {
        let folder = project();
        let docs = folder.path().join("docs");
        let mut tree = FolderTree::new(folder.path().to_path_buf());
        tree.open(&docs);
        read_all(&mut tree);
        tree.close(&docs);
        fs::write(docs.join("new.md"), "").unwrap();
        tree.toggle(&docs);
        assert!(shown(&tree).contains(&"  design.md".into()));
        assert_eq!(read_all(&mut tree), [docs]);
        assert!(shown(&tree).contains(&"  new.md".into()));
    }

    #[test]
    fn an_answer_to_an_older_question_is_dropped() {
        let root = PathBuf::from("/root");
        let mut tree = FolderTree::new(root.clone());
        let first = tree.take_wanted();
        assert!(tree.take_wanted().is_empty(), "asked twice");
        tree.refresh();
        let second = tree.take_wanted();
        assert!(!tree.take_read(&first[0], Ok(vec![entry("old", EntryKind::File)])));
        assert!(tree.take_read(&second[0], Ok(vec![entry("new", EntryKind::File)])));
        assert!(!tree.take_read(&first[0], Ok(Vec::new())));
        assert_eq!(shown(&tree), ["new"]);
    }

    #[test]
    fn revealing_a_file_keeps_the_root_it_is_under() {
        let folder = project();
        let root = folder.path();
        let mut tree = FolderTree::new(root.to_path_buf());
        tree.reveal(&root.join("docs/reports/1.html"));
        read_all(&mut tree);
        assert_eq!(tree.root(), root);
        assert!(shown(&tree).contains(&"    1.html".into()));
        // A name that only begins alike is another folder.
        let mut tree = FolderTree::new(root.join("doc"));
        tree.reveal(&root.join("docs/design.md"));
        assert_eq!(tree.root(), root.join("docs"));
    }

    #[test]
    fn going_up_keeps_what_was_shown() {
        let folder = project();
        let mut tree = FolderTree::new(folder.path().join("docs"));
        read_all(&mut tree);
        assert!(tree.go_up());
        read_all(&mut tree);
        assert_eq!(tree.root(), folder.path());
        assert!(shown(&tree).contains(&"  design.md".into()));
        assert!(!FolderTree::new("/".into()).go_up());
    }

    #[test]
    fn a_folder_that_went_away_says_so() {
        let folder = project();
        let docs = folder.path().join("docs");
        let mut tree = FolderTree::new(docs.clone());
        read_all(&mut tree);
        fs::remove_dir_all(&docs).unwrap();
        tree.refresh();
        read_all(&mut tree);
        assert_eq!(shown(&tree), ["(unreadable)"]);
    }

    #[cfg(unix)]
    #[test]
    fn a_link_back_up_is_followed_only_as_far_as_it_is_opened() {
        let folder = project();
        let up = folder.path().join("docs/up");
        std::os::unix::fs::symlink(folder.path(), &up).unwrap();
        let mut tree = FolderTree::new(folder.path().join("docs"));
        tree.open(&up);
        assert_eq!(read_all(&mut tree).len(), 2);
        assert!(shown(&tree).contains(&"  docs/".into()));
    }

    #[test]
    fn what_can_be_opened() {
        let folder = tempfile::tempdir().unwrap();
        let file = |name: &str, bytes: &[u8]| {
            let path = folder.path().join(name);
            fs::write(&path, bytes).unwrap();
            path
        };
        assert!(can_open(&file("empty", b"")));
        assert!(can_open(&file("text.md", "日本語".as_bytes())));
        assert!(!can_open(&file("picture.png", b"\x89PNG\r\n")));
        assert!(!can_open(&file("cut.txt", &"日".as_bytes()[..2])));
        // A character across the end of the part that is read.
        let long = format!("{}日本語", "a".repeat(HEAD - 1));
        assert!(can_open(&file("long.txt", long.as_bytes())));
        let large = folder.path().join("large.txt");
        fs::File::create(&large)
            .unwrap()
            .set_len(LARGE_FILE_BYTES + 1)
            .unwrap();
        assert!(!can_open(&large));
        assert!(!can_open(folder.path()));
        assert!(!can_open(&folder.path().join("nothing")));
    }
}
