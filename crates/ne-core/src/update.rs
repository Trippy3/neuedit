//! New versions of Neu Edit: what GitHub tells of the latest one, when to ask again, and how
//! this copy is brought up to date. Neu Edit never does that itself.
//!
//! Only the number of a version is taken from outside. The page opened for it is put together
//! here.

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::disk::{self, Expected, SaveError};
use crate::edition;

/// Asked for the latest version. It answers by leading on to the page of that release, and
/// never to one of a draft or a candidate.
pub const LATEST: &str = "https://github.com/Trippy3/neuedit/releases/latest";
const RELEASE: &str = "https://github.com/Trippy3/neuedit/releases/tag/v";
/// Asked without being told to, no more often than this.
pub const EVERY: Duration = Duration::from_secs(24 * 60 * 60);
/// A number of a version is no longer than this.
const MOST_DIGITS: usize = 6;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version([u32; 3]);

impl Version {
    /// `None` for anything but three numbers with dots between them.
    pub fn parse(text: &str) -> Option<Self> {
        let mut numbers = text.split('.').map(|part| {
            let is_number = (1..=MOST_DIGITS).contains(&part.len())
                && part.bytes().all(|byte| byte.is_ascii_digit())
                && (part == "0" || !part.starts_with('0'));
            is_number.then(|| part.parse().ok()).flatten()
        });
        let version = [numbers.next()??, numbers.next()??, numbers.next()??];
        numbers.next().is_none().then_some(Self(version))
    }

    /// The page that tells what is new in it, and has it to download.
    pub fn page(self) -> String {
        format!("{RELEASE}{self}")
    }

    /// Whether it is newer than `own`, which may be a candidate for a version (`0.5.0-rc.1`).
    pub fn is_newer_than(self, own: &str) -> bool {
        let (number, candidate) = match own.split_once('-') {
            Some((number, _)) => (number, true),
            None => (own, false),
        };
        Self::parse(number).is_some_and(|own| self > own || (candidate && self == own))
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [major, minor, patch] = self.0;
        write!(f, "{major}.{minor}.{patch}")
    }
}

/// The version whose page GitHub leads to from [`LATEST`].
pub fn released(location: &str) -> Option<Version> {
    Version::parse(location.strip_prefix(RELEASE)?)
}

/// Why there is no answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    Unreachable,
    /// It answered something else.
    Unclear,
}

impl Failure {
    pub fn told(self) -> &'static str {
        match self {
            Failure::Unreachable => "GitHub に接続できませんでした",
            Failure::Unclear => "GitHub から新しいバージョンを読み取れませんでした",
        }
    }
}

/// What is kept between two runs of Neu Edit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Record {
    /// When GitHub was last asked, in seconds since 1970, whether or not it answered.
    pub asked: Option<u64>,
    pub latest: Option<Version>,
    /// The version the user has seen in the menu, which is not pointed out again.
    pub seen: Option<Version>,
}

/// As it is written. What cannot be read counts as not there.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Written {
    asked: Option<u64>,
    latest: Option<String>,
    seen: Option<String>,
}

impl Record {
    fn parse(text: &str) -> Self {
        let written: Written = toml::from_str(text).unwrap_or_default();
        let version = |text: Option<String>| Version::parse(&text?);
        Self {
            asked: written.asked,
            latest: version(written.latest),
            seen: version(written.seen),
        }
    }

    fn text(&self) -> io::Result<String> {
        toml::to_string(&Written {
            asked: self.asked,
            latest: self.latest.map(|version| version.to_string()),
            seen: self.seen.map(|version| version.to_string()),
        })
        .map_err(io::Error::other)
    }

    /// The latest version, if it is newer than `own`.
    pub fn newer_than(&self, own: &str) -> Option<Version> {
        self.latest.filter(|latest| latest.is_newer_than(own))
    }

    /// Whether to ask without being told to. `now` as `asked`, which lies ahead of it if the
    /// clock was put back.
    pub fn is_due(&self, now: u64) -> bool {
        self.asked
            .is_none_or(|asked| now < asked || now - asked >= EVERY.as_secs())
    }

    /// Nothing is kept yet if there is no file, or none that can be read.
    pub fn load(path: &Path) -> Self {
        let bytes = disk::read_bytes(path).unwrap_or_default();
        Self::parse(&String::from_utf8_lossy(&bytes))
    }

    pub fn save(&self, path: &Path) -> Result<(), SaveError> {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let expected = match disk::read(path) {
            Ok(there) => Expected::Unchanged(there.stamp),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Expected::Missing,
            Err(error) => return Err(error.into()),
        };
        disk::save(path, self.text()?.as_bytes(), expected).map(|_| ())
    }
}

/// `$XDG_STATE_HOME/neuedit/update.toml`, or `~/.local/state/neuedit/update.toml`.
pub fn record_path() -> Option<PathBuf> {
    let absolute = |name| {
        let path = PathBuf::from(std::env::var_os(name)?);
        path.is_absolute().then_some(path)
    };
    let state = absolute("XDG_STATE_HOME").or_else(|| Some(absolute("HOME")?.join(".local/state")));
    Some(state?.join(edition::folder()).join("update.toml"))
}

/// How this copy can be brought up to date.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    Apt,
    Homebrew,
    /// By hand, from the page of the release. Also whenever it is not certain.
    Page,
}

impl Way {
    /// What to do, and the command to do it with if there is one.
    pub fn told(self) -> (&'static str, Option<&'static str>) {
        match self {
            Way::Apt => (
                "ターミナルで実行してください",
                Some("sudo apt update && sudo apt install --only-upgrade neuedit"),
            ),
            Way::Homebrew => (
                "Neu Edit を終了してからターミナルで実行してください",
                Some("brew upgrade --cask neuedit"),
            ),
            Way::Page => ("GitHub のリリースページからダウンロードできます", None),
        }
    }

    /// For the program running. It looks at files, and runs nothing.
    pub fn here() -> Self {
        let program = std::env::current_exe().and_then(std::fs::canonicalize);
        let Ok(program) = program else {
            return Way::Page;
        };
        let casks = ["/opt/homebrew/Caskroom", "/usr/local/Caskroom"].map(Path::new);
        Self::of(&program, Path::new("/var/lib/apt/lists"), &casks)
    }

    fn of(program: &Path, apt_lists: &Path, casks: &[&Path]) -> Self {
        if program == Path::new("/usr/bin/neuedit") && apt_knows(apt_lists) {
            return Way::Apt;
        }
        // …/Neu Edit.app/Contents/MacOS/neuedit
        let app = program
            .ancestors()
            .find(|folder| folder.extension().is_some_and(|ending| ending == "app"));
        match app {
            Some(app) if casks.iter().any(|casks| cask_leads_to(casks, app)) => Way::Homebrew,
            _ => Way::Page,
        }
    }
}

/// Whether apt has read the list of Neu Edit's repository: a package installed by hand is not
/// updated by apt without one.
fn apt_knows(lists: &Path) -> bool {
    std::fs::read_dir(lists)
        .into_iter()
        .flatten()
        .flatten()
        .any(|list| {
            let name = list.file_name();
            let name = name.to_string_lossy();
            name.starts_with("github.com_Trippy3_neuedit_releases_") && name.ends_with("_Packages")
        })
}

/// Whether Homebrew installed `app`: it leaves a link to the app in a folder of the version.
fn cask_leads_to(casks: &Path, app: &Path) -> bool {
    let Some(name) = app.file_name() else {
        return false;
    };
    std::fs::read_dir(casks.join("neuedit"))
        .into_iter()
        .flatten()
        .flatten()
        .any(|version| {
            let link = version.path().join(name);
            link.is_symlink() && std::fs::canonicalize(link).is_ok_and(|leads| leads == app)
        })
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn version(text: &str) -> Version {
        Version::parse(text).unwrap()
    }

    #[test]
    fn only_three_plain_numbers_are_a_version() {
        assert_eq!(version("0.5.1").to_string(), "0.5.1");
        assert_eq!(version("10.20.300").to_string(), "10.20.300");
        for text in [
            "",
            "0",
            "0.5",
            "0.5.1.2",
            "v0.5.1",
            "0.5.1-rc.1",
            "0.5.x",
            "0.05.1",
            "+0.5.1",
            " 0.5.1",
            "0.5.1\n",
            "0..1",
            "0.5.1234567",
            "0.5.１",
        ] {
            assert_eq!(Version::parse(text), None, "{text:?}");
        }
    }

    #[test]
    fn numbers_count_and_not_letters() {
        assert!(version("0.10.0").is_newer_than("0.9.9"));
        assert!(version("1.0.0").is_newer_than("0.99.99"));
        assert!(!version("0.5.0").is_newer_than("0.5.0"));
        assert!(!version("0.4.9").is_newer_than("0.5.0"));
        assert!(!version("0.5.0").is_newer_than("not a version"));
        // A candidate comes before what it is one for.
        assert!(version("0.5.0").is_newer_than("0.5.0-rc.1"));
        assert!(!version("0.4.0").is_newer_than("0.5.0-rc.1"));
    }

    #[test]
    fn only_the_page_of_a_release_tells_a_version() {
        assert_eq!(
            released("https://github.com/Trippy3/neuedit/releases/tag/v0.4.0"),
            Some(version("0.4.0"))
        );
        for location in [
            "https://github.com/Trippy3/neuedit/releases",
            "https://github.com/Trippy3/neuedit/releases/tag/0.4.0",
            "https://github.com/Trippy3/neuedit/releases/tag/v0.4.0?x=1",
            "https://github.com/Trippy3/neuedit/releases/tag/v0.4.0-rc.1",
            "http://github.com/Trippy3/neuedit/releases/tag/v0.4.0",
            "https://example.com/Trippy3/neuedit/releases/tag/v0.4.0",
            "https://github.com/login",
        ] {
            assert_eq!(released(location), None, "{location}");
        }
        assert_eq!(released(&version("0.5.1").page()), Some(version("0.5.1")));
    }

    #[test]
    fn asks_once_a_day() {
        let day = EVERY.as_secs();
        let asked = |asked| Record {
            asked,
            ..Record::default()
        };
        assert!(asked(None).is_due(0));
        assert!(!asked(Some(1000)).is_due(1000));
        assert!(!asked(Some(1000)).is_due(1000 + day - 1));
        assert!(asked(Some(1000)).is_due(1000 + day));
        assert!(asked(Some(1000)).is_due(999), "the clock was put back");
    }

    #[test]
    fn what_was_found_is_kept() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("neuedit/update.toml");
        assert_eq!(Record::load(&path), Record::default());
        let first = Record {
            asked: Some(5),
            ..Record::default()
        };
        let second = Record {
            asked: Some(1_798_000_000),
            latest: Some(version("0.5.1")),
            seen: Some(version("0.5.1")),
        };
        for record in [first, second] {
            record.save(&path).unwrap();
            assert_eq!(Record::load(&path), record);
        }
        assert_eq!(second.newer_than("0.5.0"), Some(version("0.5.1")));
        assert_eq!(second.newer_than("0.5.1"), None, "it was installed");
        for text in ["", "asked = \"x\"", "[[", "\u{0}"] {
            fs::write(&path, text).unwrap();
            assert_eq!(Record::load(&path), Record::default(), "{text:?}");
        }
        fs::write(&path, "latest = \"https://example.com\"\nlater = 1\n").unwrap();
        assert_eq!(Record::load(&path), Record::default());
    }

    #[test]
    fn apt_is_named_only_where_it_has_the_repository() {
        let lists = tempfile::tempdir().unwrap();
        let of = |program: &str| Way::of(Path::new(program), lists.path(), &[]);
        fs::write(lists.path().join("archive.ubuntu.com_x_Packages"), "").unwrap();
        assert_eq!(of("/usr/bin/neuedit"), Way::Page);
        let ours = "github.com_Trippy3_neuedit_releases_latest_download_Packages";
        fs::write(lists.path().join(ours), "").unwrap();
        assert_eq!(of("/usr/bin/neuedit"), Way::Apt);
        assert_eq!(of("/home/a/neuedit/target/release/neuedit"), Way::Page);
        let nowhere = lists.path().join("none");
        assert_eq!(
            Way::of(Path::new("/usr/bin/neuedit"), &nowhere, &[]),
            Way::Page
        );
    }

    #[cfg(unix)]
    #[test]
    fn homebrew_is_named_only_for_the_app_it_installed() {
        let folder = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(folder.path()).unwrap();
        let (casks, app) = (
            root.join("Caskroom"),
            root.join("Applications/Neu Edit.app"),
        );
        let program = app.join("Contents/MacOS/neuedit");
        fs::create_dir_all(program.parent().unwrap()).unwrap();
        let of = |program: &Path| Way::of(program, &root, &[&root.join("none"), &casks]);
        assert_eq!(of(&program), Way::Page);
        let version = casks.join("neuedit/0.5.0");
        fs::create_dir_all(&version).unwrap();
        assert_eq!(of(&program), Way::Page);
        std::os::unix::fs::symlink(&app, version.join("Neu Edit.app")).unwrap();
        assert_eq!(of(&program), Way::Homebrew);
        // Another copy beside it.
        let other = root.join("Downloads/Neu Edit.app");
        fs::create_dir_all(&other).unwrap();
        assert_eq!(of(&other.join("Contents/MacOS/neuedit")), Way::Page);
        assert_eq!(of(&root.join("bin/neuedit")), Way::Page);
    }
}
