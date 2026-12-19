//! What the HTML preview's private scheme may serve.
//!
//! An HTML file is loaded as `neuedit://localhost/<name>` and may load files from
//! its own folder and below: never dotfiles (`.env`, `.git/`), never anything
//! outside the folder (`..`, symlinks out), and only the types [`mime`] lists:
//! pages, scripts, styles, images, fonts and media. Every response carries
//! [`CSP`], which blocks network access outside the scheme.

use std::path::{Component, Path, PathBuf};

pub const SCHEME: &str = "neuedit";

pub const CSP: &str = "default-src 'none'; \
    script-src 'unsafe-inline' neuedit:; style-src 'unsafe-inline' neuedit:; \
    img-src neuedit: data:; font-src neuedit: data:; media-src neuedit:; \
    connect-src 'none'; frame-src 'none'; form-action 'none'; base-uri 'none'";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    BadEncoding,
    Dotfile,
    OutsideFolder,
    Missing,
    NotServed,
}

/// The URL that loads `file_name` from the scheme's root.
pub fn url_for(file_name: &str) -> String {
    format!("{SCHEME}://localhost/{}", percent_encode(file_name))
}

/// Map a request path to a file under `root` (which must be canonical).
pub fn resolve(root: &Path, request_path: &str) -> Result<PathBuf, Refusal> {
    let decoded = percent_decode(request_path).ok_or(Refusal::BadEncoding)?;
    let relative = Path::new(decoded.trim_start_matches('/'));
    check_components(relative)?;
    let path = root
        .join(relative)
        .canonicalize()
        .map_err(|_| Refusal::Missing)?;
    // Symlinks inside the folder may point outside it, or at a dotfile.
    let real_relative = path
        .strip_prefix(root)
        .map_err(|_| Refusal::OutsideFolder)?;
    check_components(real_relative)?;
    if mime(&path).is_none() {
        return Err(Refusal::NotServed);
    }
    Ok(path)
}

/// Whether a request asks for the page itself: `page_name`, the name it was loaded as
/// ([`url_for`]). What that name now leads to on disk does not matter, as the page's own
/// bytes are the ones its document holds. A dotfile is never the page, as [`resolve`]
/// refuses it.
pub fn is_page(request_path: &str, page_name: &str) -> bool {
    let Some(decoded) = percent_decode(request_path) else {
        return false;
    };
    let relative = decoded.trim_start_matches('/');
    relative == page_name && check_components(Path::new(relative)).is_ok()
}

/// Whether the file `path` may be shown as a page: an HTML file by its own name, not a
/// dotfile. As the page is then served from memory under that name ([`is_page`]), this
/// is checked when its bytes are taken, which is where [`resolve`] would refuse a data
/// file (a link named `.html` may lead to one).
pub fn may_be_page(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    !name.starts_with('.') && mime(path).is_some_and(|mime| mime.starts_with("text/html"))
}

fn check_components(relative: &Path) -> Result<(), Refusal> {
    for component in relative.components() {
        match component {
            Component::Normal(part) if part.to_string_lossy().starts_with('.') => {
                return Err(Refusal::Dotfile);
            }
            Component::Normal(_) => {}
            _ => return Err(Refusal::OutsideFolder),
        }
    }
    Ok(())
}

/// The Content-Type for a served file; `None` for types that are not served.
pub fn mime(path: &Path) -> Option<&'static str> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    Some(match extension.as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "ico" => "image/x-icon",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        _ => return None,
    })
}

fn percent_encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~/".contains(&byte) {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn percent_decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            // `from_str_radix` would also take a sign, as in "%+1".
            let hex = bytes
                .get(index + 1..index + 3)
                .filter(|hex| hex.iter().all(u8::is_ascii_hexdigit))?;
            out.push(u8::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok()?);
            index += 3;
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(out).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn site() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("site");
        fs::create_dir_all(root.join("img")).unwrap();
        fs::create_dir_all(root.join(".git")).unwrap();
        fs::write(root.join("週次レポート 1.html"), "<p>").unwrap();
        fs::write(root.join("img/chart.png"), "png").unwrap();
        fs::write(root.join(".env"), "SECRET=1").unwrap();
        fs::write(root.join(".git/config"), "").unwrap();
        fs::write(root.join("data.sqlite"), "").unwrap();
        fs::write(dir.path().join("outside.png"), "png").unwrap();
        let root = root.canonicalize().unwrap();
        (dir, root)
    }

    #[test]
    fn serves_assets_under_the_folder() {
        let (_dir, root) = site();
        assert_eq!(
            resolve(&root, "/img/chart.png"),
            Ok(root.join("img/chart.png"))
        );
        let url = url_for("週次レポート 1.html");
        let path = url.strip_prefix("neuedit://localhost").unwrap();
        assert_eq!(resolve(&root, path), Ok(root.join("週次レポート 1.html")));
    }

    #[test]
    fn refuses_dotfiles_escapes_and_unknown_types() {
        let (_dir, root) = site();
        assert_eq!(resolve(&root, "/.env"), Err(Refusal::Dotfile));
        assert_eq!(resolve(&root, "/%2Eenv"), Err(Refusal::Dotfile));
        assert_eq!(resolve(&root, "/.git/config"), Err(Refusal::Dotfile));
        assert_eq!(
            resolve(&root, "/../outside.png"),
            Err(Refusal::OutsideFolder)
        );
        assert_eq!(
            resolve(&root, "/%2E%2E/outside.png"),
            Err(Refusal::OutsideFolder)
        );
        assert_eq!(
            resolve(&root, "/img/../../outside.png"),
            Err(Refusal::OutsideFolder)
        );
        assert_eq!(resolve(&root, "/data.sqlite"), Err(Refusal::NotServed));
        assert_eq!(resolve(&root, "/missing.png"), Err(Refusal::Missing));
        assert_eq!(resolve(&root, "/%E3%81"), Err(Refusal::BadEncoding));
        assert_eq!(resolve(&root, "/bad%zz.png"), Err(Refusal::BadEncoding));
        assert_eq!(resolve(&root, "/%+1.png"), Err(Refusal::BadEncoding));
    }

    #[cfg(unix)]
    #[test]
    fn refuses_symlinks_that_leave_the_folder() {
        let (dir, root) = site();
        std::os::unix::fs::symlink(dir.path().join("outside.png"), root.join("link.png")).unwrap();
        assert_eq!(resolve(&root, "/link.png"), Err(Refusal::OutsideFolder));
        // A link to a dotfile inside the folder, given a served extension.
        fs::write(root.join(".git/secret.css"), "").unwrap();
        std::os::unix::fs::symlink(root.join(".git/secret.css"), root.join("style.css")).unwrap();
        assert_eq!(resolve(&root, "/style.css"), Err(Refusal::Dotfile));
    }

    #[test]
    fn the_page_is_known_by_the_name_it_was_loaded_as() {
        let name = "週次レポート 1.html";
        let url = url_for(name);
        let path = url.strip_prefix("neuedit://localhost").unwrap();
        assert!(is_page(path, name));
        assert!(is_page("/main.html", "main.html"));
        // Nothing on disk is consulted: the file may be gone, or lead elsewhere.
        assert!(is_page("/gone.html", "gone.html"));
    }

    #[test]
    fn other_requests_are_not_the_page() {
        assert!(!is_page("/other.html", "main.html"));
        assert!(!is_page("/sub/main.html", "main.html"));
        assert!(!is_page("/./main.html", "main.html"));
        assert!(!is_page("/main.html/", "main.html"));
        assert!(!is_page("/main.htm", "main.html"));
        assert!(!is_page("/%E3%81", "main.html"));
        // A dotfile page stays refused, as `resolve` refuses it.
        assert!(!is_page("/.secret.html", ".secret.html"));
    }

    #[test]
    fn only_html_files_may_be_pages() {
        assert!(may_be_page(Path::new("/site/main.html")));
        assert!(may_be_page(Path::new("/site/REPORT.HTM")));
        assert!(may_be_page(Path::new("/site/週次レポート 1.html")));
        assert!(!may_be_page(Path::new("/site/data.json")));
        assert!(!may_be_page(Path::new("/site/data.txt")));
        assert!(!may_be_page(Path::new("/site/main")));
        assert!(!may_be_page(Path::new("/site/main.html.env")));
        assert!(!may_be_page(Path::new("/site/.secret.html")));
        assert!(!may_be_page(Path::new("/")));
    }

    #[test]
    fn mime_types() {
        assert_eq!(mime(Path::new("a.HTML")), Some("text/html; charset=utf-8"));
        assert_eq!(mime(Path::new("a.woff2")), Some("font/woff2"));
        assert_eq!(mime(Path::new("a.svg")), Some("image/svg+xml"));
        assert_eq!(mime(Path::new("a.env")), None);
        // Pages cannot fetch (CSP `connect-src 'none'`); JSON would only risk exposing settings.
        assert_eq!(mime(Path::new("settings.json")), None);
        assert_eq!(mime(Path::new("Makefile")), None);
    }

    #[test]
    fn percent_encoding_round_trips() {
        for name in ["週次レポート 1.html", "a+b%c.html", "plain-name_1.~.html"] {
            assert_eq!(percent_decode(&percent_encode(name)).as_deref(), Some(name));
        }
        assert_eq!(percent_encode("a b"), "a%20b");
    }
}
