//! What one `neuedit` sends the running one, and what it answers.
//!
//! Request: `NEUEDIT2\n`, a theme byte (0: as is, 1: light, 2: dark), then per path a
//! little-endian `u32` length and the path's bytes. Paths are absolute.
//! Reply: `ok\n` once the files are open (tabs selected or added, windows created),
//! `retry\n` if the running Neu Edit is quitting and cannot take them, or `failed\n` and what
//! went wrong, for the user, if it took them and could not open all of them.

use std::ffi::OsString;
use std::os::unix::ffi::{OsStrExt as _, OsStringExt as _};
use std::path::PathBuf;

use crate::config::ThemeChoice;

const MAGIC: &[u8] = b"NEUEDIT2\n";
const FAILED: &[u8] = b"failed\n";
/// Requests larger than this are refused.
pub(super) const MAX_REQUEST: usize = 1024 * 1024;
/// More of a reply than this is not read. It may name every path of a request.
pub(super) const MAX_REPLY: usize = 4 * MAX_REQUEST;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Request {
    /// `--light` or `--dark` given to the sending `neuedit`.
    pub theme: Option<ThemeChoice>,
    pub paths: Vec<PathBuf>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reply {
    Opened,
    /// The running Neu Edit is quitting; start over (it will soon release the lock).
    Retry,
    /// The running Neu Edit took the request and could not open all of the files. With what
    /// went wrong, for the user.
    Failed(String),
}

pub fn encode(request: &Request) -> Vec<u8> {
    let mut bytes = MAGIC.to_vec();
    bytes.push(match request.theme {
        None => 0,
        Some(ThemeChoice::Light) => 1,
        Some(ThemeChoice::Dark) => 2,
    });
    for path in &request.paths {
        let path = path.as_os_str().as_bytes();
        bytes.extend_from_slice(&(path.len() as u32).to_le_bytes());
        bytes.extend_from_slice(path);
    }
    bytes
}

pub fn decode(bytes: &[u8]) -> Result<Request, String> {
    if bytes.len() > MAX_REQUEST {
        return Err("request too large".into());
    }
    let rest = bytes.strip_prefix(MAGIC).ok_or("not a Neu Edit request")?;
    let (&theme, mut rest) = rest.split_first().ok_or("truncated request")?;
    let theme = match theme {
        0 => None,
        1 => Some(ThemeChoice::Light),
        2 => Some(ThemeChoice::Dark),
        other => return Err(format!("unknown theme {other}")),
    };
    let mut paths = Vec::new();
    while !rest.is_empty() {
        let (length, tail) = rest.split_at_checked(4).ok_or("truncated request")?;
        let length = u32::from_le_bytes(length.try_into().expect("four bytes")) as usize;
        let (path, tail) = tail.split_at_checked(length).ok_or("truncated request")?;
        let path = PathBuf::from(OsString::from_vec(path.to_vec()));
        if !path.is_absolute() {
            return Err(format!("not an absolute path: {}", path.display()));
        }
        paths.push(path);
        rest = tail;
    }
    Ok(Request { theme, paths })
}

impl Reply {
    pub(super) fn bytes(&self) -> Vec<u8> {
        match self {
            Reply::Opened => b"ok\n".to_vec(),
            Reply::Retry => b"retry\n".to_vec(),
            Reply::Failed(said) => [FAILED, said.as_bytes()].concat(),
        }
    }

    pub(super) fn parse(bytes: &[u8]) -> Option<Reply> {
        match bytes {
            b"ok\n" => Some(Reply::Opened),
            b"retry\n" => Some(Reply::Retry),
            _ => {
                let said = bytes.strip_prefix(FAILED)?;
                Some(Reply::Failed(String::from_utf8_lossy(said).into_owned()))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(theme: Option<ThemeChoice>, names: &[&str]) -> Request {
        Request {
            theme,
            paths: names.iter().map(PathBuf::from).collect(),
        }
    }

    #[test]
    fn requests_round_trip() {
        for sent in [
            request(None, &["/a/週報.md", "/b/.env", "/c d/e"]),
            request(Some(ThemeChoice::Dark), &["/x"]),
            request(Some(ThemeChoice::Light), &[]),
        ] {
            assert_eq!(decode(&encode(&sent)), Ok(sent));
        }
        let odd = PathBuf::from(OsString::from_vec(vec![b'/', 0xFF, b'x']));
        let sent = Request {
            theme: None,
            paths: vec![odd],
        };
        assert_eq!(decode(&encode(&sent)), Ok(sent));
    }

    #[test]
    fn malformed_requests_are_refused() {
        assert!(decode(b"").is_err());
        assert!(decode(b"HELLO\n").is_err());
        assert!(decode(b"NEUEDIT1\n").is_err(), "the old format");
        assert!(decode(b"NEUEDIT2\n").is_err(), "no theme byte");
        assert!(decode(b"NEUEDIT2\n\x03").is_err(), "unknown theme");
        let mut truncated = encode(&request(None, &["/abc"]));
        truncated.pop();
        assert!(decode(&truncated).is_err());
        let mut huge = MAGIC.to_vec();
        huge.push(0);
        huge.extend_from_slice(&u32::MAX.to_le_bytes());
        assert!(decode(&huge).is_err());
        assert!(decode(&encode(&request(None, &["relative.md"]))).is_err());
    }

    #[test]
    fn replies_round_trip() {
        for reply in [
            Reply::Opened,
            Reply::Retry,
            Reply::Failed(String::new()),
            Reply::Failed("/x/週報.md\n/y.md".into()),
        ] {
            assert_eq!(Reply::parse(&reply.bytes()), Some(reply));
        }
        assert_eq!(Reply::parse(b""), None);
        assert_eq!(Reply::parse(b"ok"), None);
    }
}
