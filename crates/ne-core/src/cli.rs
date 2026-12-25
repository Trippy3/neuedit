//! Command line: `neuedit [--light | --dark] [--foreground] [--] [FILE...]`.

use std::ffi::OsString;
use std::path::PathBuf;

use crate::config::ThemeChoice;
use crate::told;

/// The option of [`Start::Launched`]. Not for users.
pub const LAUNCHED: &str = "--launched";

pub const USAGE: &str = "usage: neuedit [--light | --dark] [--foreground] [--] [FILE...]";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Args {
    pub files: Vec<PathBuf>,
    /// Overrides the configured theme for this run.
    pub theme: Option<ThemeChoice>,
    pub start: Start,
}

/// Which process is to be Neu Edit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Start {
    /// A new one, so that the terminal is free again ([`crate::launch`]).
    #[default]
    Apart,
    /// This one, until its windows are closed: `--foreground`.
    Foreground,
    /// This one: it is the new one of [`Start::Apart`].
    Launched,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    Open(Args),
    Help,
    Version,
}

/// Parse the arguments after the program name.
pub fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Command, String> {
    let mut parsed = Args::default();
    let mut options_ended = false;
    for arg in args {
        if options_ended {
            parsed.files.push(arg.into());
            continue;
        }
        match arg.to_str() {
            Some("--") => options_ended = true,
            Some("-h" | "--help") => return Ok(Command::Help),
            Some("-V" | "--version") => return Ok(Command::Version),
            Some("--light") => parsed.theme = Some(ThemeChoice::Light),
            Some("--dark") => parsed.theme = Some(ThemeChoice::Dark),
            Some("--foreground") => parsed.start = Start::Foreground,
            Some(LAUNCHED) => parsed.start = Start::Launched,
            Some(flag) if flag.starts_with('-') && flag != "-" => {
                return Err(format!("unknown option {}\n{USAGE}", told::line(flag)));
            }
            _ => parsed.files.push(arg.into()),
        }
    }
    Ok(Command::Open(parsed))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_strs(args: &[&str]) -> Result<Command, String> {
        parse(args.iter().map(OsString::from))
    }

    #[test]
    fn files_and_theme() {
        assert_eq!(
            parse_strs(&["--dark", "a.md", ".env"]),
            Ok(Command::Open(Args {
                files: vec!["a.md".into(), ".env".into()],
                theme: Some(ThemeChoice::Dark),
                ..Default::default()
            }))
        );
        assert_eq!(parse_strs(&[]), Ok(Command::Open(Args::default())));
    }

    #[test]
    fn which_process_is_to_be_neu_edit() {
        for (args, start) in [
            (&["a.md"][..], Start::Apart),
            (&["--foreground", "a.md"], Start::Foreground),
            (&[LAUNCHED, "a.md"], Start::Launched),
        ] {
            let Ok(Command::Open(parsed)) = parse_strs(args) else {
                panic!("{args:?} should open a file");
            };
            assert_eq!((parsed.start, parsed.files), (start, vec!["a.md".into()]));
        }
        assert!(!USAGE.contains(LAUNCHED));
    }

    #[test]
    fn an_unknown_option_is_told_in_one_line() {
        let said = parse_strs(&["--bad\nusage: fake\u{1b}[31m"]).unwrap_err();
        assert_eq!(
            said,
            format!("unknown option --bad�usage: fake�[31m\n{USAGE}")
        );
    }

    #[test]
    fn double_dash_ends_options() {
        assert_eq!(
            parse_strs(&["--", "--dark"]),
            Ok(Command::Open(Args {
                files: vec!["--dark".into()],
                ..Default::default()
            }))
        );
    }

    #[test]
    fn help_version_and_unknown_flags() {
        assert_eq!(parse_strs(&["-h"]), Ok(Command::Help));
        assert_eq!(parse_strs(&["a.md", "--help"]), Ok(Command::Help));
        assert_eq!(parse_strs(&["--version"]), Ok(Command::Version));
        assert!(parse_strs(&["--darkk"]).unwrap_err().contains("--darkk"));
        // A lone "-" is a file name, not a flag.
        assert_eq!(
            parse_strs(&["-"]),
            Ok(Command::Open(Args {
                files: vec!["-".into()],
                ..Default::default()
            }))
        );
    }

    #[cfg(unix)]
    #[test]
    fn non_utf8_file_names_are_kept() {
        use std::os::unix::ffi::OsStringExt as _;
        let name = OsString::from_vec(vec![b'a', 0xFF, b'.', b't']);
        assert_eq!(
            parse([name.clone()]),
            Ok(Command::Open(Args {
                files: vec![PathBuf::from(name)],
                ..Default::default()
            }))
        );
    }
}
