//! Command line: `neuedit [--light | --dark] [--] [FILE...]`.

use std::ffi::OsString;
use std::path::PathBuf;

use crate::config::ThemeChoice;

pub const USAGE: &str = "usage: neuedit [--light | --dark] [--] [FILE...]";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Args {
    pub files: Vec<PathBuf>,
    /// Overrides the configured theme for this run.
    pub theme: Option<ThemeChoice>,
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
            Some(flag) if flag.starts_with('-') && flag != "-" => {
                return Err(format!("unknown option {flag}\n{USAGE}"));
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
            }))
        );
        assert_eq!(parse_strs(&[]), Ok(Command::Open(Args::default())));
    }

    #[test]
    fn double_dash_ends_options() {
        assert_eq!(
            parse_strs(&["--", "--dark"]),
            Ok(Command::Open(Args {
                files: vec!["--dark".into()],
                theme: None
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
                theme: None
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
                theme: None
            }))
        );
    }
}
