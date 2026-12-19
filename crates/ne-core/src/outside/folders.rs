//! The folders watched for open files.
//!
//! A folder is watched while it holds an open file. How many open files it holds and
//! whether the watch actually stands are kept apart: a watch can fail to start, and a
//! folder that is deleted or moved takes its watch with it. Folders without a watch are
//! tried again (`unwatched`) until the folder is back.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Default)]
pub struct Folders {
    folders: HashMap<PathBuf, Folder>,
}

struct Folder {
    /// Open files in the folder.
    references: usize,
    /// Whether the platform watch on the folder stands.
    watching: bool,
}

impl Folders {
    pub fn new() -> Self {
        Self::default()
    }

    /// A file in `folder` opened. Returns whether to try watching the folder now.
    pub fn add(&mut self, folder: &Path) -> bool {
        let entry = self.folders.entry(folder.to_path_buf()).or_insert(Folder {
            references: 0,
            watching: false,
        });
        entry.references += 1;
        !entry.watching
    }

    /// A file in `folder` closed. Returns whether to stop watching the folder.
    pub fn remove(&mut self, folder: &Path) -> bool {
        let Some(entry) = self.folders.get_mut(folder) else {
            return false;
        };
        entry.references -= 1;
        if entry.references > 0 {
            return false;
        }
        self.folders
            .remove(folder)
            .is_some_and(|entry| entry.watching)
    }

    /// Whether trying to watch `folder` worked.
    pub fn set_watching(&mut self, folder: &Path, watching: bool) {
        if let Some(entry) = self.folders.get_mut(folder) {
            entry.watching = watching;
        }
    }

    /// The folder itself was deleted or moved. Returns whether its watch stood, and
    /// so should be dropped.
    pub fn lost(&mut self, folder: &Path) -> bool {
        self.folders
            .get_mut(folder)
            .is_some_and(|entry| std::mem::replace(&mut entry.watching, false))
    }

    /// Folders holding open files but no watch, to try again.
    pub fn unwatched(&self) -> Vec<PathBuf> {
        let mut unwatched: Vec<PathBuf> = self
            .folders
            .iter()
            .filter(|(_, entry)| !entry.watching)
            .map(|(folder, _)| folder.clone())
            .collect();
        unwatched.sort();
        unwatched
    }

    pub fn contains(&self, folder: &Path) -> bool {
        self.folders.contains_key(folder)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        PathBuf::from("/work").join(name)
    }

    #[test]
    fn a_folder_is_watched_once_for_its_files() {
        let mut folders = Folders::new();
        assert!(folders.add(&folder("a")));
        folders.set_watching(&folder("a"), true);
        assert!(!folders.add(&folder("a")));
        assert!(folders.unwatched().is_empty());
    }

    #[test]
    fn a_watch_that_failed_is_tried_again() {
        let mut folders = Folders::new();
        assert!(folders.add(&folder("a")));
        folders.set_watching(&folder("a"), false);
        assert_eq!(folders.unwatched(), vec![folder("a")]);
        // Another file in the folder tries again too.
        assert!(folders.add(&folder("a")));
        folders.set_watching(&folder("a"), true);
        assert!(folders.unwatched().is_empty());
    }

    #[test]
    fn the_last_file_closing_stops_the_watch() {
        let mut folders = Folders::new();
        folders.add(&folder("a"));
        folders.set_watching(&folder("a"), true);
        folders.add(&folder("a"));
        assert!(!folders.remove(&folder("a")));
        assert!(folders.contains(&folder("a")));
        assert!(folders.remove(&folder("a")));
        assert!(!folders.contains(&folder("a")));
    }

    #[test]
    fn a_folder_without_a_watch_has_none_to_stop() {
        let mut folders = Folders::new();
        folders.add(&folder("a"));
        folders.set_watching(&folder("a"), false);
        assert!(!folders.remove(&folder("a")));
        assert!(!folders.contains(&folder("a")));
        assert!(folders.unwatched().is_empty());
    }

    #[test]
    fn a_lost_folder_is_tried_again_until_it_is_back() {
        let mut folders = Folders::new();
        folders.add(&folder("a"));
        folders.set_watching(&folder("a"), true);
        assert!(folders.lost(&folder("a")));
        assert_eq!(folders.unwatched(), vec![folder("a")]);
        // Already lost: no watch to drop.
        assert!(!folders.lost(&folder("a")));
        folders.set_watching(&folder("a"), true);
        assert!(folders.unwatched().is_empty());
        assert!(folders.contains(&folder("a")));
    }

    #[test]
    fn unknown_folders_are_left_alone() {
        let mut folders = Folders::new();
        assert!(!folders.remove(&folder("a")));
        assert!(!folders.lost(&folder("a")));
        folders.set_watching(&folder("a"), true);
        assert!(!folders.contains(&folder("a")));
    }

    #[test]
    fn unwatched_folders_come_in_order() {
        let mut folders = Folders::new();
        for name in ["c", "a", "b"] {
            folders.add(&folder(name));
            folders.set_watching(&folder(name), false);
        }
        assert_eq!(
            folders.unwatched(),
            vec![folder("a"), folder("b"), folder("c")]
        );
    }
}
