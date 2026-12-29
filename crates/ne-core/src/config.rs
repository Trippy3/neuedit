//! Settings, read from a TOML file. The settings screen changes it (`settings_file`), and so
//! may the user.
//!
//! A missing file means the defaults. A broken file also starts with the
//! defaults, and the reason is shown to the user rather than ignored.
//!
//! ```toml
//! theme = "dark"              # "system" (default), "light" or "dark"
//! font_size = 18              # of Markdown and source: 12 to 24, 16 by default
//! window = "windows"          # "tabs" (default) or "windows": one window per file
//! new_file = "text"           # "markdown" (default) or "text"
//!
//! [update]
//! check = true                # ask GitHub once a day for a new version; false by default
//!
//! [images]
//! allowed_domains = []        # not used now, and kept so that older files can be read
//! ```

use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::edition;

/// The theme asked for on the command line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeChoice {
    Light,
    Dark,
}

/// The theme as it is set.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeSetting {
    /// As the desktop is.
    #[default]
    System,
    Light,
    Dark,
}

impl ThemeSetting {
    pub fn is_dark(self, system_is_dark: bool) -> bool {
        match self {
            ThemeSetting::System => system_is_dark,
            ThemeSetting::Light => false,
            ThemeSetting::Dark => true,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WindowMode {
    #[default]
    Tabs,
    Windows,
}

/// What an untitled document is until it has a name.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NewFile {
    #[default]
    Markdown,
    Text,
}

/// The size of the text of Markdown, in pixels. That of source goes with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct FontSize(u8);

impl FontSize {
    pub const LEAST: FontSize = FontSize(12);
    pub const MOST: FontSize = FontSize(24);

    pub fn new(pixels: i64) -> Option<Self> {
        let size = FontSize(u8::try_from(pixels).ok()?);
        (Self::LEAST..=Self::MOST).contains(&size).then_some(size)
    }

    pub fn pixels(self) -> u8 {
        self.0
    }

    /// `None` past either end.
    pub fn stepped(self, by: i8) -> Option<Self> {
        Self::new(i64::from(self.0) + i64::from(by))
    }

    /// How many times as large as by default.
    pub fn scale(self) -> f32 {
        f32::from(self.0) / f32::from(Self::default().0)
    }
}

impl Default for FontSize {
    fn default() -> Self {
        FontSize(16)
    }
}

impl<'de> Deserialize<'de> for FontSize {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let pixels = i64::deserialize(deserializer)?;
        FontSize::new(pixels).ok_or_else(|| {
            let (least, most) = (Self::LEAST.0, Self::MOST.0);
            serde::de::Error::custom(format!("font_size は {least} から {most} までです"))
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Update {
    /// Ask GitHub for a new version now and then.
    pub check: bool,
}

/// Not used: pictures from the network are never loaded. A file that has it is still read.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Images {
    /// Host names, lowercased.
    pub allowed_domains: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub theme: ThemeSetting,
    pub font_size: FontSize,
    pub window: WindowMode,
    pub new_file: NewFile,
    pub update: Update,
    pub images: Images,
}

/// Why the settings cannot be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unreadable {
    pub reason: String,
    /// The line the mistake is in, from 1, if it is in one.
    pub line: Option<usize>,
}

impl Unreadable {
    fn at(reason: String, text: &str, span: Option<std::ops::Range<usize>>) -> Self {
        let line = span.and_then(|span| text.get(..span.start));
        let line = line.map(|before| before.matches('\n').count() + 1);
        Self { reason, line }
    }
}

pub fn parse(text: &str) -> Result<Config, Unreadable> {
    let mut config: Config = toml::from_str(text)
        .map_err(|error| Unreadable::at(error.to_string(), text, error.span()))?;
    let mut domains = Vec::with_capacity(config.images.allowed_domains.len());
    for domain in &config.images.allowed_domains {
        domains.push(host_name(domain).ok_or_else(|| Unreadable {
            reason: format!("images.allowed_domains: \"{domain}\" はホスト名ではありません（例: \"example.com\"）"),
            line: None,
        })?);
    }
    config.images.allowed_domains = domains;
    Ok(config)
}

/// A lowercased host name, or `None` if `text` is not one (a URL, a pattern, a path).
fn host_name(text: &str) -> Option<String> {
    let valid = !text.is_empty()
        && text.split('.').all(|label| {
            !label.is_empty()
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        });
    valid.then(|| text.to_ascii_lowercase())
}

/// `$XDG_CONFIG_HOME/neuedit/config.toml`, or `~/.config/neuedit/config.toml`.
pub fn default_path() -> Option<PathBuf> {
    let xdg = std::env::var("XDG_CONFIG_HOME").ok();
    let home = std::env::var("HOME").ok();
    path_from(xdg.as_deref(), home.as_deref())
}

fn path_from(xdg_config_home: Option<&str>, home: Option<&str>) -> Option<PathBuf> {
    let base = match xdg_config_home
        .map(Path::new)
        .filter(|path| path.is_absolute())
    {
        Some(xdg) => xdg.to_path_buf(),
        None => Path::new(home.filter(|home| !home.is_empty())?).join(".config"),
    };
    Some(base.join(edition::folder()).join("config.toml"))
}

/// The settings in the file `path`. Without one, the defaults.
pub fn load(path: &Path) -> Result<Config, Unreadable> {
    let unread = |reason| Unreadable { reason, line: None };
    let bytes = match crate::disk::read_bytes(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Config::default()),
        Err(error) => return Err(unread(crate::disk::why(&error))),
    };
    let decoded = crate::document::decode(&bytes).map_err(|error| unread(error.to_string()))?;
    parse(&decoded.text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_file_means_defaults() {
        assert_eq!(parse(""), Ok(Config::default()));
        assert_eq!(Config::default().theme, ThemeSetting::System);
        assert_eq!(Config::default().font_size.pixels(), 16);
        assert!(!Config::default().update.check);
        assert_eq!(Config::default().window, WindowMode::Tabs);
    }

    #[test]
    fn reads_every_setting() {
        let config = parse(
            "theme = \"dark\"\nwindow = \"windows\"\nfont_size = 20\nnew_file = \"text\"\n[update]\ncheck = true\n[images]\nallowed_domains = [\"Raw.GitHubUserContent.com\"]\n",
        )
        .unwrap();
        assert_eq!(config.theme, ThemeSetting::Dark);
        assert_eq!(config.font_size.pixels(), 20);
        assert_eq!(config.new_file, NewFile::Text);
        assert!(config.update.check);
        assert_eq!(config.window, WindowMode::Windows);
        assert_eq!(
            config.images.allowed_domains,
            vec!["raw.githubusercontent.com".to_string()]
        );
    }

    #[test]
    fn typos_and_bad_values_are_errors() {
        let unknown = parse("window = \"tabs\"\nthem = \"dark\"").unwrap_err();
        assert!(unknown.reason.contains("them"));
        assert_eq!(unknown.line, Some(2));
        assert!(parse("theme = \"solarized\"").is_err());
        assert_eq!(parse("\n\ntheme = \n").unwrap_err().line, Some(3));
        for size in ["11", "25", "-16", "16.5", "\"16\"", "99999999999"] {
            assert!(parse(&format!("font_size = {size}")).is_err(), "{size}");
        }
    }

    #[test]
    fn the_size_of_text_has_two_ends() {
        assert_eq!(FontSize::LEAST.stepped(-1), None);
        assert_eq!(FontSize::MOST.stepped(1), None);
        assert_eq!(
            FontSize::default().stepped(1).map(FontSize::pixels),
            Some(17)
        );
        assert_eq!(FontSize::MOST.scale(), 1.5);
    }

    #[test]
    fn the_theme_follows_the_desktop_unless_set() {
        assert!(ThemeSetting::System.is_dark(true) && !ThemeSetting::System.is_dark(false));
        assert!(ThemeSetting::Dark.is_dark(false) && !ThemeSetting::Light.is_dark(true));
    }

    #[test]
    fn domains_must_be_bare_host_names() {
        for bad in [
            "https://example.com",
            "example.com/images",
            "",
            "exa mple.com",
            "*.example.com",
        ] {
            let text = format!("[images]\nallowed_domains = [\"{bad}\"]");
            assert!(parse(&text).is_err(), "{bad:?} should be refused");
        }
        assert!(parse("[images]\nallowed_domains = [\"user-images.github.com\"]").is_ok());
    }

    #[test]
    fn config_location_follows_xdg() {
        assert_eq!(
            path_from(Some("/x"), Some("/h")),
            Some(PathBuf::from("/x/neuedit/config.toml"))
        );
        assert_eq!(
            path_from(None, Some("/h")),
            Some(PathBuf::from("/h/.config/neuedit/config.toml"))
        );
        // A relative XDG_CONFIG_HOME is invalid per the spec and ignored.
        assert_eq!(
            path_from(Some("rel"), Some("/h")),
            Some(PathBuf::from("/h/.config/neuedit/config.toml"))
        );
        assert_eq!(path_from(Some(""), None), None);
    }

    #[test]
    fn a_missing_file_is_no_mistake_and_a_broken_one_is() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        assert_eq!(load(&path), Ok(Config::default()));

        std::fs::write(&path, "theme = 1").unwrap();
        assert_eq!(load(&path).unwrap_err().line, Some(1));
        std::fs::write(&path, b"\xff\xfe").unwrap();
        assert!(load(&path).is_err());
        // As some editors write it.
        std::fs::write(&path, "\u{feff}theme = \"dark\"\r\n").unwrap();
        assert_eq!(load(&path).unwrap().theme, ThemeSetting::Dark);
        assert!(load(dir.path()).is_err(), "a folder");
    }
}
