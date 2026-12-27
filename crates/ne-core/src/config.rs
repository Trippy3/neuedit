//! Settings, read from a TOML file. There is no settings screen in the MVP.
//!
//! A missing file means the defaults. A broken file also starts with the
//! defaults, and the reason is shown to the user rather than ignored.
//!
//! ```toml
//! theme = "dark"              # "light" (default) or "dark"
//! window = "windows"          # "tabs" (default) or "windows": one window per file
//!
//! [images]
//! allowed_domains = ["raw.githubusercontent.com"]   # loaded without asking
//! ```

use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::edition;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeChoice {
    #[default]
    Light,
    Dark,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WindowMode {
    #[default]
    Tabs,
    Windows,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Images {
    /// Host names whose images load without asking, lowercased.
    pub allowed_domains: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub theme: ThemeChoice,
    pub window: WindowMode,
    pub images: Images,
}

pub fn parse(text: &str) -> Result<Config, String> {
    let mut config: Config = toml::from_str(text).map_err(|error| error.to_string())?;
    let mut domains = Vec::with_capacity(config.images.allowed_domains.len());
    for domain in &config.images.allowed_domains {
        domains.push(host_name(domain).ok_or_else(|| {
            format!("images.allowed_domains: \"{domain}\" はホスト名ではありません（例: \"example.com\"）")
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

/// The settings to start with, and a message for the user if the file was unusable.
pub fn load(path: &Path) -> (Config, Option<String>) {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return (Config::default(), None);
        }
        Err(error) => {
            return (
                Config::default(),
                Some(format!("{}: {error}", path.display())),
            );
        }
    };
    match parse(&text) {
        Ok(config) => (config, None),
        Err(error) => (
            Config::default(),
            Some(format!("{}: {error}", path.display())),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_file_means_defaults() {
        assert_eq!(parse(""), Ok(Config::default()));
        assert_eq!(Config::default().theme, ThemeChoice::Light);
        assert_eq!(Config::default().window, WindowMode::Tabs);
    }

    #[test]
    fn reads_every_setting() {
        let config = parse(
            "theme = \"dark\"\nwindow = \"windows\"\n[images]\nallowed_domains = [\"Raw.GitHubUserContent.com\"]\n",
        )
        .unwrap();
        assert_eq!(config.theme, ThemeChoice::Dark);
        assert_eq!(config.window, WindowMode::Windows);
        assert_eq!(
            config.images.allowed_domains,
            vec!["raw.githubusercontent.com".to_string()]
        );
    }

    #[test]
    fn typos_and_bad_values_are_errors() {
        assert!(parse("them = \"dark\"").unwrap_err().contains("them"));
        assert!(parse("theme = \"solarized\"").is_err());
        assert!(parse("theme = ").is_err());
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
    fn load_falls_back_to_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("config.toml");
        assert_eq!(load(&missing), (Config::default(), None));

        std::fs::write(&missing, "theme = 1").unwrap();
        let (config, warning) = load(&missing);
        assert_eq!(config, Config::default());
        assert!(warning.unwrap().contains("config.toml"));
    }
}
