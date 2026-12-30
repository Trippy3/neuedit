//! Changing one setting in the settings file, and nothing else in it: comments, the order,
//! blank lines, settings that are not on the screen, the line endings and a BOM stay.
//!
//! The file is read anew for each change. If another program changes it meanwhile, the change
//! is made again on what is there then, so that neither is lost.

use std::fs;
use std::io;
use std::path::Path;

use toml_edit::{DocumentMut, Item, Table, Value, value};

use crate::config::{
    self, Config, FontSize, NewFile, ThemeSetting, Unreadable, Update, WindowMode,
};
use crate::disk::{self, Expected, SaveError};
use crate::document::{self, Format};

/// How often it is tried on a file that keeps changing.
const TIMES: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Theme(ThemeSetting),
    FontSize(FontSize),
    Window(WindowMode),
    NewFile(NewFile),
    CheckForUpdates(bool),
}

impl Change {
    /// `config` with it.
    pub fn made_in(self, config: Config) -> Config {
        match self {
            Change::Theme(theme) => Config { theme, ..config },
            Change::FontSize(font_size) => Config {
                font_size,
                ..config
            },
            Change::Window(window) => Config { window, ..config },
            Change::NewFile(new_file) => Config { new_file, ..config },
            Change::CheckForUpdates(check) => Config {
                update: Update { check },
                ..config
            },
        }
    }

    /// The table it is in, if any, its key, and what it becomes.
    fn entry(self) -> (Option<&'static str>, &'static str, Value) {
        match self {
            Change::Theme(theme) => {
                let name = match theme {
                    ThemeSetting::System => "system",
                    ThemeSetting::Light => "light",
                    ThemeSetting::Dark => "dark",
                };
                (None, "theme", name.into())
            }
            Change::FontSize(size) => (None, "font_size", i64::from(size.pixels()).into()),
            Change::Window(WindowMode::Tabs) => (None, "window", "tabs".into()),
            Change::Window(WindowMode::Windows) => (None, "window", "windows".into()),
            Change::NewFile(NewFile::Markdown) => (None, "new_file", "markdown".into()),
            Change::NewFile(NewFile::Text) => (None, "new_file", "text".into()),
            Change::CheckForUpdates(on) => (Some("update"), "check", on.into()),
        }
    }
}

/// Why a setting was not changed. The file is as it was.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotChanged {
    Unreadable(Unreadable),
    Unwritable(String),
}

impl NotChanged {
    fn unwritable(error: &io::Error) -> Self {
        Self::Unwritable(match error.kind() {
            io::ErrorKind::PermissionDenied => "書き込み権限がありません".into(),
            _ => disk::why(error),
        })
    }
}

/// Make `change` in the settings file `path`, which need not be there. Returns the settings as
/// they are then, with what was changed by hand meanwhile.
pub fn change(path: &Path, change: Change) -> Result<Config, NotChanged> {
    change_with(path, change, || {})
}

/// [`change`], running `between` after each time the file was read (to change it, in tests).
fn change_with(
    path: &Path,
    change: Change,
    mut between: impl FnMut(),
) -> Result<Config, NotChanged> {
    for _ in 0..TIMES {
        let (bytes, expected) = match disk::read(path) {
            Ok(loaded) => (loaded.bytes, Expected::Unchanged(loaded.stamp)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                (Vec::new(), Expected::Missing)
            }
            Err(error) => return Err(NotChanged::unwritable(&error)),
        };
        let (text, format) = decode(&bytes)?;
        let text = changed(&text, change)?;
        let config = config::parse(&text).map_err(NotChanged::Unreadable)?;
        between();
        ensure_writable(path)?;
        match disk::save(path, &document::encode(&text, format), expected) {
            Ok(_) => return Ok(config),
            Err(SaveError::Changed { .. }) => {}
            Err(SaveError::Io(error)) => return Err(NotChanged::unwritable(&error)),
            Err(error @ SaveError::NotAllowed(_)) => {
                return Err(NotChanged::Unwritable(error.to_string()));
            }
        }
    }
    let reason = "ほかのプログラムが書き換えています";
    Err(NotChanged::Unwritable(reason.into()))
}

fn decode(bytes: &[u8]) -> Result<(String, Format), NotChanged> {
    match document::decode(bytes) {
        Ok(decoded) => Ok((decoded.text, decoded.format)),
        Err(error) => Err(NotChanged::Unreadable(Unreadable {
            reason: error.to_string(),
            line: None,
        })),
    }
}

/// Saving puts a new file in place of the old one, which the old one's permissions do not
/// prevent. One that is not to be written is left alone.
fn ensure_writable(path: &Path) -> Result<(), NotChanged> {
    let refused = |error| Err(NotChanged::unwritable(&error));
    match fs::OpenOptions::new().append(true).open(path) {
        Ok(_) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => match path.parent() {
            Some(folder) => fs::create_dir_all(folder).or_else(refused),
            None => Ok(()),
        },
        Err(error) => refused(error),
    }
}

/// `text` with `change` made in it.
fn changed(text: &str, change: Change) -> Result<String, NotChanged> {
    // Tells the line of a mistake, and that of a setting that is not known.
    config::parse(text).map_err(NotChanged::Unreadable)?;
    let mut file: DocumentMut = text.parse().map_err(|error: toml_edit::TomlError| {
        let reason = error.to_string();
        NotChanged::Unreadable(Unreadable { reason, line: None })
    })?;
    let (table, key, new) = change.entry();
    let place = match table {
        None => Some(file.as_table_mut() as &mut dyn toml_edit::TableLike),
        Some(table) => file
            .entry(table)
            .or_insert_with(|| Item::Table(Table::new()))
            .as_table_like_mut(),
    };
    // It is a table, or the settings could not have been read.
    if let Some(place) = place {
        set(place, key, new);
    }
    let mut changed = file.to_string();
    // It is put there when the file is written out, whether or not the file had one.
    if !text.is_empty() && !text.ends_with('\n') && changed.ends_with('\n') {
        changed.pop();
    }
    Ok(changed)
}

/// Set `key`, keeping the spaces and the comment around the value it had.
fn set(table: &mut dyn toml_edit::TableLike, key: &str, new: Value) {
    match table.get_mut(key).and_then(Item::as_value_mut) {
        Some(old) => {
            let around = old.decor().clone();
            *old = new;
            *old.decor_mut() = around;
        }
        None => {
            table.insert(key, value(new));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DARK: Change = Change::Theme(ThemeSetting::Dark);

    fn file(text: &str) -> (tempfile::TempDir, std::path::PathBuf) {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config.toml");
        fs::write(&path, text).unwrap();
        (folder, path)
    }

    fn read(path: &Path) -> String {
        fs::read_to_string(path).unwrap()
    }

    #[test]
    fn only_the_value_changes() {
        for text in [
            "theme = \"light\"\n",
            "# mine\n\n  theme   =  \"light\"   # for the day\nwindow = \"tabs\"\n",
            "window = \"tabs\"\ntheme = \"light\"",
            "theme = \"light\"\n\n[images] # none\nallowed_domains = [\n  \"example.com\", # one\n]\n",
            "theme = \"light\"\r\n# two\r\nwindow = \"tabs\"\r\n",
            "\u{feff}theme = \"light\"\r\n",
            "\u{feff}# first\ntheme = \"light\"\n",
        ] {
            let (_folder, path) = file(text);
            let config = change(&path, DARK).unwrap();
            assert_eq!(config.theme, ThemeSetting::Dark);
            assert_eq!(read(&path), text.replacen("\"light\"", "\"dark\"", 1));
        }
    }

    #[test]
    fn a_new_setting_goes_before_the_tables() {
        let (_folder, path) = file("window = \"tabs\"\n\n[images]\nallowed_domains = []\n");
        change(&path, Change::FontSize(FontSize::MOST)).unwrap();
        let text = "window = \"tabs\"\nfont_size = 24\n\n[images]\nallowed_domains = []\n";
        assert_eq!(read(&path), text);
    }

    #[test]
    fn every_change_is_read_back() {
        let (_folder, path) = file("");
        change(&path, DARK).unwrap();
        change(&path, Change::FontSize(FontSize::LEAST)).unwrap();
        change(&path, Change::Window(WindowMode::Windows)).unwrap();
        change(&path, Change::NewFile(NewFile::Text)).unwrap();
        let config = change(&path, Change::CheckForUpdates(true)).unwrap();
        assert_eq!(config, config::load(&path).unwrap());
        assert_eq!(config.theme, ThemeSetting::Dark);
        assert_eq!(config.font_size, FontSize::LEAST);
        assert_eq!(config.window, WindowMode::Windows);
        assert_eq!(config.new_file, NewFile::Text);
        assert!(config.update.check);
        for (change_back, text) in [
            (Change::Theme(ThemeSetting::System), "theme = \"system\""),
            (Change::Window(WindowMode::Tabs), "window = \"tabs\""),
            (
                Change::NewFile(NewFile::Markdown),
                "new_file = \"markdown\"",
            ),
            (Change::CheckForUpdates(false), "check = false"),
        ] {
            let before = config::load(&path).unwrap();
            let after = change(&path, change_back).unwrap();
            assert_eq!(after, change_back.made_in(before));
            assert!(read(&path).contains(text), "{text}");
        }
    }

    #[test]
    fn a_table_may_be_written_in_any_way() {
        for text in [
            "[update]\ncheck = false\n",
            "update.check = false\n",
            "update = { check = false }\n",
        ] {
            let (_folder, path) = file(text);
            assert!(
                change(&path, Change::CheckForUpdates(true))
                    .unwrap()
                    .update
                    .check
            );
            assert_eq!(read(&path), text.replace("false", "true"));
        }
        let (_folder, path) = file("update = {}\n");
        assert!(
            change(&path, Change::CheckForUpdates(true))
                .unwrap()
                .update
                .check
        );
    }

    #[test]
    fn the_file_and_its_folder_are_made() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("neuedit/config.toml");
        change(&path, DARK).unwrap();
        assert_eq!(read(&path), "theme = \"dark\"\n");
    }

    #[test]
    fn a_file_with_a_mistake_is_left_alone() {
        for (text, line) in [("window = \"tabs\"\ntheme = \n", 2), ("colour = 1\n", 1)] {
            let (_folder, path) = file(text);
            let Err(NotChanged::Unreadable(told)) = change(&path, DARK) else {
                panic!("changed: {}", read(&path));
            };
            assert_eq!(told.line, Some(line));
            assert_eq!(read(&path), text);
        }
    }

    #[test]
    fn what_another_program_changes_meanwhile_is_kept() {
        let (_folder, path) = file("theme = \"light\"\n");
        let mut once = false;
        let config = change_with(&path, DARK, || {
            if !std::mem::replace(&mut once, true) {
                fs::write(&path, "# mine\ntheme = \"light\"\nwindow = \"windows\"\n").unwrap();
            }
        });
        assert_eq!(config.unwrap().window, WindowMode::Windows);
        assert_eq!(
            read(&path),
            "# mine\ntheme = \"dark\"\nwindow = \"windows\"\n"
        );
    }

    #[test]
    fn a_file_that_keeps_changing_is_left_to_the_other_program() {
        let (_folder, path) = file("");
        let mut times = 0;
        let refused = change_with(&path, DARK, || {
            times += 1;
            fs::write(&path, format!("# {times}\n")).unwrap();
        });
        assert!(matches!(refused, Err(NotChanged::Unwritable(_))));
        assert_eq!(read(&path), format!("# {TIMES}\n"));
    }

    #[cfg(unix)]
    #[test]
    fn a_link_stays_one_and_a_read_only_file_is_not_replaced() {
        use std::os::unix::fs::{PermissionsExt as _, symlink};
        let (folder, path) = file("theme = \"light\"\n");
        let link = folder.path().join("link.toml");
        symlink(&path, &link).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
        change(&link, DARK).unwrap();
        assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
        assert_eq!(read(&path), "theme = \"dark\"\n");
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o640
        );

        fs::set_permissions(&path, fs::Permissions::from_mode(0o444)).unwrap();
        if fs::OpenOptions::new().append(true).open(&path).is_ok() {
            return; // root may write it all the same
        }
        let refused = change(&link, Change::Theme(ThemeSetting::Light));
        let told = "書き込み権限がありません".to_owned();
        assert_eq!(refused, Err(NotChanged::Unwritable(told)));
        assert_eq!(read(&path), "theme = \"dark\"\n");
    }
}
