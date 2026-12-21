//! Words for the question asked before a window with unsaved files closes.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::status::path_label;

/// The most files named one by one; the rest are counted.
pub const LISTED: usize = 10;

/// One line per file, by its name. Files that share a name are shown by their whole
/// path (the home folder as `~`), so each line tells which file it is. Past [`LISTED`]
/// files, the last line counts the rest.
pub fn file_list(paths: &[PathBuf], home: Option<&Path>) -> String {
    let name = |path: &Path| {
        path.file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string())
    };
    let mut seen: HashMap<String, usize> = HashMap::new();
    for path in paths {
        *seen.entry(name(path)).or_default() += 1;
    }
    let mut lines: Vec<String> = paths
        .iter()
        .take(LISTED)
        .map(|path| {
            let name = name(path);
            if seen[&name] > 1 {
                path_label(path, home)
            } else {
                name
            }
        })
        .collect();
    if paths.len() > LISTED {
        lines.push(format!("ほか {} ファイル", paths.len() - LISTED));
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(list: &[&str]) -> Vec<PathBuf> {
        list.iter().map(PathBuf::from).collect()
    }

    #[test]
    fn lists_files_by_name() {
        let list = file_list(&paths(&["/w/a/report.md", "/w/b/.env"]), None);
        assert_eq!(list, "report.md\n.env");
    }

    #[test]
    fn shows_whole_paths_for_files_that_share_a_name() {
        let home = Path::new("/home/me");
        let list = file_list(
            &paths(&["/home/me/a/README.md", "/srv/README.md", "/w/notes.md"]),
            Some(home),
        );
        assert_eq!(list, "~/a/README.md\n/srv/README.md\nnotes.md");
    }

    #[test]
    fn counts_the_files_past_the_listed_ones() {
        let many: Vec<PathBuf> = (0..12)
            .map(|i| PathBuf::from(format!("/w/{i}.md")))
            .collect();
        let list = file_list(&many, None);
        let lines: Vec<&str> = list.lines().collect();
        assert_eq!(lines.len(), LISTED + 1);
        assert_eq!(lines[0], "0.md");
        assert_eq!(lines[LISTED - 1], "9.md");
        assert_eq!(lines[LISTED], "ほか 2 ファイル");
    }

    #[test]
    fn exactly_the_listed_number_needs_no_count() {
        let ten: Vec<PathBuf> = (0..LISTED)
            .map(|i| PathBuf::from(format!("/w/{i}.md")))
            .collect();
        assert_eq!(file_list(&ten, None).lines().count(), LISTED);
    }
}
