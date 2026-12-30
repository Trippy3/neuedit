//! Neu Edit, or the copy that is being tried beside it.
//!
//! Someone who tries the next version must not lose the one they work with, so the trial has
//! settings and a running instance of its own. What tells them apart is the program's name.

use std::path::Path;

const TRIAL: &str = "neuedit-dev";

/// The name of the folders that this program keeps its things in.
pub fn folder() -> &'static str {
    let program = std::env::current_exe().ok();
    // Not the name of a link to it.
    let program = program.map(|program| std::fs::canonicalize(&program).unwrap_or(program));
    folder_of(program.as_deref())
}

/// Whether this is the copy that is being tried.
pub fn is_trial() -> bool {
    folder() == TRIAL
}

fn folder_of(program: Option<&Path>) -> &'static str {
    match program.and_then(Path::file_name) {
        Some(name) if name == TRIAL => TRIAL,
        _ => "neuedit",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_trial_has_folders_of_its_own() {
        let folder = |program: &str| folder_of(Some(Path::new(program)));
        assert_eq!(
            folder("/x/Neu Edit Dev.app/Contents/MacOS/neuedit-dev"),
            "neuedit-dev"
        );
        for program in ["/usr/bin/neuedit", "/x/neuedit-dev/neuedit", "/x/other"] {
            assert_eq!(folder(program), "neuedit", "{program}");
        }
        assert_eq!(folder_of(None), "neuedit");
    }
}
