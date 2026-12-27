//! The files that macOS hands an app, which come as URLs (`file:///Users/me/%E8%A6%8B.md`).

use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt as _;
use std::path::PathBuf;

/// The path that `url` names. `None` if it is not a file of this computer.
pub fn path_of(url: &str) -> Option<PathBuf> {
    let (scheme, rest) = url.split_once("://")?;
    if !scheme.eq_ignore_ascii_case("file") {
        return None;
    }
    let slash = rest.find('/')?;
    let (host, path) = rest.split_at(slash);
    if !(host.is_empty() || host.eq_ignore_ascii_case("localhost")) {
        return None;
    }
    // A `?` or `#` that belongs to the name comes encoded.
    let path = path.split(['?', '#']).next()?;
    let bytes = decoded(path)?;
    // No file has such a name, and what a C function made of it would be another path.
    (!bytes.contains(&0)).then(|| OsString::from_vec(bytes).into())
}

/// `text` with each `%XX` as the byte it stands for.
fn decoded(text: &str) -> Option<Vec<u8>> {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.bytes();
    while let Some(byte) = rest.next() {
        if byte != b'%' {
            bytes.push(byte);
            continue;
        }
        let high = char::from(rest.next()?).to_digit(16)?;
        let low = char::from(rest.next()?).to_digit(16)?;
        bytes.push((high * 16 + low) as u8);
    }
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_a_file() {
        for (url, path) in [
            ("file:///Users/me/a.md", "/Users/me/a.md"),
            ("file://localhost/a.md", "/a.md"),
            ("FILE:///a.md", "/a.md"),
            ("file:///%E8%A6%8B%E6%9C%AC%20%281%29.md", "/見本 (1).md"),
            ("file:///100%25%3F%23.md", "/100%?#.md"),
            ("file:///a+b.md", "/a+b.md"),
            ("file:///a.md#part", "/a.md"),
        ] {
            assert_eq!(path_of(url), Some(PathBuf::from(path)), "{url}");
        }
    }

    #[test]
    fn keeps_a_name_that_is_not_utf8() {
        let path = path_of("file:///%FF.md").unwrap();
        assert_eq!(path.into_os_string().into_vec(), b"/\xff.md");
    }

    #[test]
    fn refuses_what_is_not_a_file_here() {
        for url in [
            "https://example.com/a.md",
            "file://server/a.md",
            "file:a.md",
            "file://",
            "/a.md",
            "",
            "file:///a%2",
            "file:///a%zz.md",
            "file:///a%00b.md",
        ] {
            assert_eq!(path_of(url), None, "{url}");
        }
    }
}
