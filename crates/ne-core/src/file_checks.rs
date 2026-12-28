//! Which files Neu Edit can open, as the folder pane shows them.
//!
//! What was found is only good for showing: a file may have changed since. Whoever is about
//! to open one looks again ([`FileChecks::look_now`]).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::disk::{self, OpenSize, classify};
use crate::kind::{is_picture, is_text};
use crate::picture::{self, Refusal};

/// Whether Neu Edit can open `path`: a file that is not too large and, by its first part,
/// UTF-8 or a picture. It may still turn out not to be, further on.
pub fn can_open(path: &Path) -> bool {
    let Ok(head) = disk::read_head(path) else {
        return false;
    };
    if is_picture(&head.bytes, head.whole()) {
        // What tells its size may come later in the file: only a size that is seen counts.
        let too_large = matches!(picture::look(&head.bytes), Err(Refusal::TooLarge(_)));
        return head.len <= picture::MOST_BYTES && !too_large;
    }
    classify(head.len) == OpenSize::Normal && is_text(&head.bytes, head.whole())
}

/// Files to look into. Handed back with what was found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asked {
    pub files: Vec<PathBuf>,
    question: u64,
}

#[derive(Default)]
struct Check {
    /// `None` until known.
    can_open: Option<bool>,
    /// The last question about it.
    question: u64,
}

/// What was found about files, and which are to be looked into (again).
#[derive(Default)]
pub struct FileChecks {
    checks: HashMap<PathBuf, Check>,
    /// Counts the questions. Never starts over, so no late answer passes for a newer one.
    question: u64,
    /// The last question from before the files may have changed.
    outdated: u64,
}

impl FileChecks {
    /// The files may have changed. Until they are looked into again, they are shown by what
    /// was found before.
    pub fn outdate(&mut self) {
        self.outdated = self.question;
    }

    pub fn clear(&mut self) {
        self.checks.clear();
    }

    /// Those of `files` that were not asked about since they may have changed.
    pub fn ask<'a>(&mut self, files: impl Iterator<Item = &'a Path>) -> Option<Asked> {
        let question = self.question + 1;
        let mut asked = Vec::new();
        for file in files {
            let check = self.checks.entry(file.to_path_buf()).or_default();
            if check.question <= self.outdated {
                check.question = question;
                asked.push(file.to_path_buf());
            }
        }
        if asked.is_empty() {
            return None;
        }
        self.question = question;
        Some(Asked {
            files: asked,
            question,
        })
    }

    /// Whether each file of `asked` can be opened. What was asked about again since is
    /// dropped.
    pub fn answer(&mut self, asked: Asked, can_open: Vec<bool>) {
        for (file, can_open) in asked.files.iter().zip(can_open) {
            if let Some(check) = self.checks.get_mut(file)
                && check.question == asked.question
            {
                check.can_open = Some(can_open);
            }
        }
    }

    /// Look into `file` here and now, as it is about to be opened.
    pub fn look_now(&mut self, file: &Path) -> bool {
        self.question += 1;
        let can_open = can_open(file);
        let check = Check {
            can_open: Some(can_open),
            question: self.question,
        };
        self.checks.insert(file.to_path_buf(), check);
        can_open
    }

    /// Whether `file` is to be shown as one that cannot be opened.
    pub fn cannot_open(&self, file: &Path) -> bool {
        (self.checks.get(file)).is_some_and(|check| check.can_open == Some(false))
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::disk::{HEAD, LARGE_FILE_BYTES};

    fn ask(checks: &mut FileChecks, file: &str) -> Option<Asked> {
        checks.ask([Path::new(file)].into_iter())
    }

    #[test]
    fn a_file_is_asked_about_once_until_it_may_have_changed() {
        let mut checks = FileChecks::default();
        let first = ask(&mut checks, "a").unwrap();
        assert_eq!(ask(&mut checks, "a"), None);
        checks.answer(first, vec![false]);
        assert!(checks.cannot_open(Path::new("a")));
        assert_eq!(ask(&mut checks, "a"), None);

        checks.outdate();
        let again = ask(&mut checks, "a").unwrap();
        // Shown as it was until the answer comes.
        assert!(checks.cannot_open(Path::new("a")));
        checks.answer(again, vec![true]);
        assert!(!checks.cannot_open(Path::new("a")));
    }

    #[test]
    fn a_late_answer_does_not_replace_a_newer_one() {
        let mut checks = FileChecks::default();
        let old = ask(&mut checks, "a").unwrap();
        checks.outdate();
        let new = ask(&mut checks, "a").unwrap();
        checks.answer(new, vec![true]);
        checks.answer(old, vec![false]);
        assert!(!checks.cannot_open(Path::new("a")));
    }

    #[test]
    fn an_answer_from_before_clearing_is_dropped() {
        let mut checks = FileChecks::default();
        let old = ask(&mut checks, "a").unwrap();
        checks.clear();
        checks.answer(old.clone(), vec![false]);
        assert!(!checks.cannot_open(Path::new("a")));
        let new = ask(&mut checks, "a").unwrap();
        checks.answer(old, vec![false]);
        assert!(!checks.cannot_open(Path::new("a")));
        checks.answer(new, vec![false]);
        assert!(checks.cannot_open(Path::new("a")));
    }

    #[test]
    fn looking_now_replaces_what_was_found_and_what_is_awaited() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("a.txt");
        fs::write(&file, b"\xff\xfe").unwrap();
        let mut checks = FileChecks::default();
        assert!(!checks.look_now(&file));
        assert!(checks.cannot_open(&file));

        checks.outdate();
        let awaited = checks.ask([file.as_path()].into_iter()).unwrap();
        fs::write(&file, "text").unwrap();
        assert!(checks.look_now(&file));
        checks.answer(awaited, vec![false]);
        assert!(!checks.cannot_open(&file));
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

    #[test]
    fn pictures_that_are_not_too_large_can_be_opened() {
        let dir = tempfile::tempdir().unwrap();
        let png = |width: u32| {
            let mut bytes = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
            bytes.extend(width.to_be_bytes());
            bytes.extend([0, 0, 0x1f, 0x40, 8, 6, 0, 0, 0]);
            // Where its sum belongs, which the look at a file does not need.
            bytes.extend([0; 4]);
            bytes
        };
        let path = dir.path().join("a.png");
        fs::write(&path, png(8000)).unwrap();
        assert!(can_open(&path));
        // Longer than text may be, and longer than a picture may be.
        let file = fs::OpenOptions::new().write(true).open(&path).unwrap();
        file.set_len(LARGE_FILE_BYTES + 1).unwrap();
        assert!(can_open(&path));
        file.set_len(picture::MOST_BYTES + 1).unwrap();
        assert!(!can_open(&path));
    }
}
