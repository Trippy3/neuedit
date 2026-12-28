//! What a file is, judged by its extension (a picture by what it holds), and how it opens.

use std::path::Path;

use crate::picture::Format;

/// The kinds of file Neu Edit renders differently.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileKind {
    Markdown,
    Html,
    /// Pixels, only to be looked at: it has no text, and is never saved.
    Picture,
    Text,
}

/// Rendered view or source editor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    View,
    Source,
}

/// The extensions of the pictures that are shown.
const PICTURES: [&str; 5] = ["png", "jpg", "jpeg", "webp", "gif"];

fn extension(path: &Path) -> Option<String> {
    let extension = path.extension()?.to_str()?;
    Some(extension.to_ascii_lowercase())
}

/// Whether a file that starts with `head` is text. `whole`: there is nothing after it.
pub fn is_text(head: &[u8], whole: bool) -> bool {
    match std::str::from_utf8(head) {
        Ok(_) => true,
        // Cut off within a character: only where the part ends, not the file.
        Err(error) => error.error_len().is_none() && !whole,
    }
}

impl FileKind {
    /// The kind of the file `path`, which starts with `head`. `whole`: there is nothing
    /// after it.
    pub fn of(path: &Path, head: &[u8], whole: bool) -> Self {
        if Format::of(head).is_some() {
            return FileKind::Picture;
        }
        // A damaged one, or one about to be written. Text under such a name, as Git LFS
        // leaves it in place of the picture, is read as text.
        let named = extension(path).is_some_and(|name| PICTURES.contains(&name.as_str()));
        if named && (head.is_empty() || !is_text(head, whole)) {
            return FileKind::Picture;
        }
        Self::from_path(path)
    }

    pub fn from_path(path: &Path) -> Self {
        match extension(path).as_deref() {
            Some("md" | "markdown") => FileKind::Markdown,
            Some("html" | "htm") => FileKind::Html,
            _ => FileKind::Text,
        }
    }

    /// Text opens in the editor; everything else is shown.
    pub fn initial_mode(self) -> Mode {
        match self {
            FileKind::Text => Mode::Source,
            FileKind::Markdown | FileKind::Html | FileKind::Picture => Mode::View,
        }
    }

    /// Whether the file has both a source and a rendered view, to switch between.
    pub fn renderable(self) -> bool {
        matches!(self, FileKind::Markdown | FileKind::Html)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kind_follows_the_extension_case_insensitively() {
        assert_eq!(
            FileKind::from_path(Path::new("README.md")),
            FileKind::Markdown
        );
        assert_eq!(
            FileKind::from_path(Path::new("notes.MARKDOWN")),
            FileKind::Markdown
        );
        assert_eq!(
            FileKind::from_path(Path::new("report.html")),
            FileKind::Html
        );
        assert_eq!(FileKind::from_path(Path::new("report.HTM")), FileKind::Html);
        assert_eq!(FileKind::from_path(Path::new(".env")), FileKind::Text);
        assert_eq!(
            FileKind::from_path(Path::new("config.yaml")),
            FileKind::Text
        );
        assert_eq!(FileKind::from_path(Path::new("Makefile")), FileKind::Text);
    }

    #[test]
    fn a_picture_is_known_by_what_it_holds() {
        let png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";
        for name in ["a.png", "a.JPG", "a.txt", "a.md", "a"] {
            assert_eq!(FileKind::of(Path::new(name), png, true), FileKind::Picture);
        }
        let of = |name: &str, head: &[u8], whole| FileKind::of(Path::new(name), head, whole);
        // Damaged, and about to be written.
        assert_eq!(of("a.png", b"\x89PN", true), FileKind::Picture);
        assert_eq!(of("a.jpeg", b"", true), FileKind::Picture);
        // Text all the same, also if only its start was read.
        let pointer = "version https://git-lfs.github.com/spec/v1\n";
        assert_eq!(of("a.png", pointer.as_bytes(), true), FileKind::Text);
        assert_eq!(of("a.webp", b"\xe7\x94", false), FileKind::Text);
        assert_eq!(of("a.md", b"# PNG", true), FileKind::Markdown);
        assert_eq!(of("a.bin", b"\xff\xfe", true), FileKind::Text);
    }

    #[test]
    fn rendered_kinds_open_in_the_view() {
        assert_eq!(FileKind::Markdown.initial_mode(), Mode::View);
        assert_eq!(FileKind::Html.initial_mode(), Mode::View);
        assert_eq!(FileKind::Text.initial_mode(), Mode::Source);
        assert!(FileKind::Html.renderable());
        assert!(!FileKind::Text.renderable());
        // Only to be looked at.
        assert_eq!(FileKind::Picture.initial_mode(), Mode::View);
        assert!(!FileKind::Picture.renderable());
    }
}
