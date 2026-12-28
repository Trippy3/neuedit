//! Reading a picture's file, away from the window.

use std::io;
use std::path::{Path, PathBuf};

use ne_core::disk::{self, Stamp};
use ne_core::picture::{self, MOST_BYTES, Refusal};

use super::tiles::{self, Unpacked};
use crate::picture::{LARGE_PIXELS, guarded, turn};

/// A picture as its file holds it.
pub struct Read {
    pub picture: Unpacked,
    pub file_bytes: u64,
}

pub enum Found {
    /// What was seen last.
    Same,
    Gone,
    /// The file as it is now, by its stamp if it could be read at all.
    New(Option<Stamp>, Result<Read, Refusal>),
}

pub enum Checked {
    /// Where the path led ([`disk::leads_to`]), and what was there.
    Read(Option<PathBuf>, Found),
    /// The path came to lead elsewhere while it was read: check again.
    Moved,
}

/// Reads the file `path` leads to, unless it still is what was `seen` last.
pub async fn check(path: &Path, seen: Option<Stamp>) -> Checked {
    let file = disk::leads_to(path);
    let found = read(file.as_deref().unwrap_or(path), seen).await;
    if disk::leads_to(path) != file {
        return Checked::Moved;
    }
    Checked::Read(file, found)
}

/// Whether there is a file, for a picture nobody looks at.
pub fn is_gone(path: &Path) -> bool {
    std::fs::metadata(path).is_err_and(|error| error.kind() == io::ErrorKind::NotFound)
}

async fn read(file: &Path, seen: Option<Stamp>) -> Found {
    let bytes = match disk::read_at_most(file, MOST_BYTES) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Found::Gone,
        Err(error) => return Found::New(None, Err(refusal(&error))),
    };
    let stamp = Stamp::of(&bytes);
    if seen == Some(stamp) {
        return Found::Same;
    }
    let file_bytes = bytes.len() as u64;
    let picture = unpack(&bytes).await;
    let read = picture.map(|picture| Read {
        picture,
        file_bytes,
    });
    Found::New(Some(stamp), read)
}

fn refusal(error: &io::Error) -> Refusal {
    match error.kind() {
        io::ErrorKind::InvalidData => Refusal::TooLarge(disk::why(error)),
        _ => Refusal::Unreadable(disk::why(error)),
    }
}

/// Large pictures take turns, together with those in Markdown.
async fn unpack(bytes: &[u8]) -> Result<Unpacked, Refusal> {
    let broken = |error: anyhow::Error| Refusal::Broken(format!("{error:#}"));
    let looks = guarded(|| Ok(picture::look(bytes))).map_err(broken)??;
    let looks = looks.ok_or_else(|| Refusal::Broken("no picture".into()))?;
    let _turn = match looks.size.pixels() > LARGE_PIXELS {
        true => Some(turn().await),
        false => None,
    };
    guarded(|| Ok(tiles::unpack(bytes, looks))).map_err(broken)?
}

#[cfg(test)]
mod tests {
    use std::fs;

    use futures::executor::block_on;

    use super::*;

    const GIF: &[u8] =
        b"GIF89a\x01\0\x01\0\x80\0\0\xff\0\0\0\0\0,\0\0\0\0\x01\0\x01\0\0\x02\x02D\x01\0;";

    fn found(path: &Path, seen: Option<Stamp>) -> Found {
        match block_on(check(path, seen)) {
            Checked::Read(_, found) => found,
            Checked::Moved => panic!("it moved"),
        }
    }

    #[test]
    fn a_picture_is_unpacked_once_and_again_when_it_changed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.gif");
        assert!(matches!(found(&path, None), Found::Gone));
        fs::write(&path, GIF).unwrap();
        let Found::New(Some(stamp), Ok(read)) = found(&path, None) else {
            panic!("not shown");
        };
        assert_eq!((read.picture.size.width, read.file_bytes), (1, 35));
        assert!(matches!(found(&path, Some(stamp)), Found::Same));

        // Broken, and mended again.
        fs::write(&path, &GIF[..12]).unwrap();
        let Found::New(Some(broken), Err(refusal)) = found(&path, Some(stamp)) else {
            panic!("shown");
        };
        assert!(matches!(refusal, Refusal::Broken(_)), "{refusal}");
        fs::write(&path, GIF).unwrap();
        assert!(matches!(
            found(&path, Some(broken)),
            Found::New(Some(_), Ok(_))
        ));
    }

    #[test]
    fn why_it_is_not_shown_is_told_apart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.png");
        let refused = |path: &Path| match found(path, None) {
            Found::New(_, Err(refusal)) => refusal.told(),
            _ => panic!("shown"),
        };
        fs::write(&path, "text").unwrap();
        assert_eq!(refused(&path), "この画像は表示できません");
        let file = fs::OpenOptions::new().write(true).open(&path).unwrap();
        file.set_len(MOST_BYTES + 1).unwrap();
        assert_eq!(refused(&path), "画像が大きすぎます");
        assert_eq!(refused(dir.path()), "画像を読み込めません");
    }
}
