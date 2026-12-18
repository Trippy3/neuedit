//! What a file is, judged by its extension, and how it opens.

use std::path::Path;

/// The kinds of file Neu Edit renders differently.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileKind {
    Markdown,
    Html,
    Text,
}

/// Rendered view or source editor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    View,
    Source,
}

impl FileKind {
    pub fn from_path(path: &Path) -> Self {
        let extension = path
            .extension()
            .and_then(|ext| ext.to_str())
            .map(str::to_ascii_lowercase);
        match extension.as_deref() {
            Some("md" | "markdown") => FileKind::Markdown,
            Some("html" | "htm") => FileKind::Html,
            _ => FileKind::Text,
        }
    }

    /// Markdown and HTML open rendered; everything else opens in the editor.
    pub fn initial_mode(self) -> Mode {
        if self.renderable() {
            Mode::View
        } else {
            Mode::Source
        }
    }

    /// Whether the file has a rendered view to toggle to.
    pub fn renderable(self) -> bool {
        self != FileKind::Text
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
    fn rendered_kinds_open_in_the_view() {
        assert_eq!(FileKind::Markdown.initial_mode(), Mode::View);
        assert_eq!(FileKind::Html.initial_mode(), Mode::View);
        assert_eq!(FileKind::Text.initial_mode(), Mode::Source);
        assert!(FileKind::Html.renderable());
        assert!(!FileKind::Text.renderable());
    }
}
