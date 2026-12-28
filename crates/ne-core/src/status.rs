//! What the status line says about a document.

use std::path::Path;

use unicode_segmentation::UnicodeSegmentation as _;

use crate::document::{Format, LineEnding};
use crate::picture::{Refusal, Size};

/// What is told of the pictures in a document that are not shown as their files are now.
/// Each has its file's name, the reason, and whether the picture from before is shown. The
/// first tells for all: those not shown at all come first.
pub fn pictures_label(refused: &[(String, &Refusal, bool)]) -> Option<String> {
    let first = refused.iter().find(|(_, _, stays_old)| !stays_old);
    let (name, refusal, stays_old) = first.or(refused.first())?;
    let told = if *stays_old {
        "変更後の画像を読めないため、前の内容を表示中"
    } else {
        refusal.told()
    };
    let more = match refused.len() - 1 {
        0 => String::new(),
        more => format!("、ほか {more} 件"),
    };
    Some(format!("{told}（{name}{more}）"))
}

/// How much text a document holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Counts {
    /// Characters, not counting line breaks.
    pub chars: usize,
    /// Lines; a last line break does not start another.
    pub lines: usize,
}

/// Count `text`'s characters (Unicode scalar values, as Japanese text is counted by
/// character, not by word) and lines.
pub fn count(text: &str) -> Counts {
    let chars = text.chars().filter(|c| *c != '\n' && *c != '\r').count();
    let breaks = text.matches('\n').count();
    let lines = if text.is_empty() || text.ends_with('\n') {
        breaks
    } else {
        breaks + 1
    };
    Counts { chars, lines }
}

/// "3,250 字・120 行".
pub fn counts_label(counts: Counts) -> String {
    format!(
        "{} 字・{} 行",
        thousands(counts.chars),
        thousands(counts.lines)
    )
}

fn thousands(number: usize) -> String {
    let digits = number.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// "U+3042 あ": the code point, and the character if it shows as something.
pub fn char_label(c: char) -> String {
    cluster_label(c.encode_utf8(&mut [0; 4]))
}

/// "U+304B U+3099 が": every code point of what shows as one character (an extended
/// grapheme cluster), and the character if it shows as something. A voiced mark kept
/// apart, a variation selector or a joined emoji then shows for what it is.
pub fn cluster_label(cluster: &str) -> String {
    let codes: Vec<String> = cluster
        .chars()
        .map(|c| format!("U+{:04X}", c as u32))
        .collect();
    let codes = codes.join(" ");
    if cluster.chars().all(shows_nothing) {
        codes
    } else {
        format!("{codes} {cluster}")
    }
}

/// What the status line says about the text after the cursor (`after`): its first
/// character as [`cluster_label`] gives it, or, at the end of a line, the line break by
/// name, as Sakura Editor does. `None` at the end of the text. `line_ending` is the
/// file's: the editor holds a CRLF file's line breaks as `\n`.
pub fn after_cursor_label(after: &str, line_ending: LineEnding) -> Option<String> {
    after
        .graphemes(true)
        .next()
        .map(|cluster| character_label(cluster, line_ending))
}

/// What the status line says about a selection: the character, if one is selected;
/// otherwise how many characters and lines (counted as [`count`] counts the file).
/// `None` without a selection. `line_ending` as for [`after_cursor_label`].
pub fn selection_label(selected: &str, line_ending: LineEnding) -> Option<String> {
    let mut clusters = selected.graphemes(true);
    match (clusters.next(), clusters.next()) {
        (None, _) => None,
        (Some(cluster), None) => Some(character_label(cluster, line_ending)),
        _ => {
            let counts = count(selected);
            Some(format!(
                "{} 字（{} 行）選択中",
                thousands(counts.chars),
                thousands(counts.lines)
            ))
        }
    }
}

/// One character: a line break by name (as the file has it), anything else by code
/// point.
fn character_label(cluster: &str, line_ending: LineEnding) -> String {
    match cluster {
        "\n" if line_ending == LineEnding::Crlf => "CRLF".into(),
        "\n" => "LF".into(),
        "\r\n" => "CRLF".into(),
        "\r" => "CR".into(),
        _ => cluster_label(cluster),
    }
}

/// Line breaks, tabs, spaces and the zero-width marks (a few common ones).
fn shows_nothing(c: char) -> bool {
    c.is_control()
        || c.is_whitespace()
        || matches!(c, '\u{200B}'..='\u{200F}' | '\u{2060}' | '\u{FEFF}')
}

/// "UTF-8 BOM・CRLF": what saving keeps.
pub fn format_label(format: Format) -> String {
    let encoding = if format.bom { "UTF-8 BOM" } else { "UTF-8" };
    let line_breaks = match format.line_ending {
        LineEnding::Lf => "LF",
        LineEnding::Crlf => "CRLF",
        LineEnding::Mixed => "改行が混在",
    };
    format!("{encoding}・{line_breaks}")
}

/// Pixels across and down, as `1920 × 1080`.
pub fn size_label(size: Size) -> String {
    format!("{} × {}", size.width, size.height)
}

/// How large a picture is shown, against its own size.
pub fn zoom_label(zoom: f64) -> String {
    let percent = zoom * 100.0;
    if percent < 10.0 {
        format!("{percent:.1}%")
    } else {
        format!("{percent:.0}%")
    }
}

/// How long a file is.
pub fn bytes_label(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    let bytes_in = |unit: f64| bytes as f64 / unit;
    if bytes < 1024 {
        format!("{bytes} バイト")
    } else if bytes_in(KB) < 999.5 {
        format!("{:.0} KB", bytes_in(KB))
    } else {
        format!("{:.1} MB", bytes_in(KB * KB))
    }
}

/// "12 行、5 列", from a line and column counted from 1.
pub fn position_label(line: usize, column: usize) -> String {
    format!("{line} 行、{column} 列")
}

/// The path, with the home folder written as `~`.
pub fn path_label(path: &Path, home: Option<&Path>) -> String {
    match home.and_then(|home| path.strip_prefix(home).ok()) {
        Some(rest) if rest.as_os_str().is_empty() => "~".into(),
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::{Format, LineEnding};
    use crate::picture::Size;
    use std::path::Path;

    #[test]
    fn pictures_that_are_not_shown_are_told_with_the_reason() {
        let (large, broken) = (
            Refusal::TooLarge(String::new()),
            Refusal::Broken(String::new()),
        );
        let old = ("old.png".to_string(), &broken, true);
        let new = ("a.png".to_string(), &large, false);
        assert_eq!(pictures_label(&[]), None);
        assert_eq!(
            pictures_label(std::slice::from_ref(&old)).unwrap(),
            "変更後の画像を読めないため、前の内容を表示中（old.png）"
        );
        assert_eq!(
            pictures_label(&[old, new]).unwrap(),
            "画像が大きすぎます（a.png、ほか 1 件）"
        );
    }

    #[test]
    fn counts_characters_without_line_breaks_and_lines() {
        assert_eq!(count(""), Counts { chars: 0, lines: 0 });
        assert_eq!(count("あい\nう"), Counts { chars: 3, lines: 2 });
        assert_eq!(count("a\n"), Counts { chars: 1, lines: 1 });
        assert_eq!(count("a\r\nb\r\n"), Counts { chars: 2, lines: 2 });
        assert_eq!(count("\n\n"), Counts { chars: 0, lines: 2 });
        assert_eq!(count("😀"), Counts { chars: 1, lines: 1 });
    }

    #[test]
    fn counts_read_with_separators() {
        assert_eq!(
            counts_label(Counts {
                chars: 3250,
                lines: 120
            }),
            "3,250 字・120 行"
        );
        assert_eq!(counts_label(Counts { chars: 0, lines: 0 }), "0 字・0 行");
        assert_eq!(
            counts_label(Counts {
                chars: 1_234_567,
                lines: 1000
            }),
            "1,234,567 字・1,000 行"
        );
    }

    #[test]
    fn a_character_reads_as_its_code_point_and_glyph() {
        assert_eq!(char_label('あ'), "U+3042 あ");
        assert_eq!(char_label('A'), "U+0041 A");
        assert_eq!(char_label('😀'), "U+1F600 😀");
        // Characters that show nothing are given by code point alone.
        assert_eq!(char_label('\n'), "U+000A");
        assert_eq!(char_label('\t'), "U+0009");
        assert_eq!(char_label(' '), "U+0020");
        assert_eq!(char_label('\u{3000}'), "U+3000");
        assert_eq!(char_label('\u{200B}'), "U+200B");
        assert_eq!(char_label('\u{FEFF}'), "U+FEFF");
    }

    #[test]
    fn a_cluster_reads_as_all_its_code_points() {
        assert_eq!(cluster_label("あ"), "U+3042 あ");
        // A voiced mark kept apart (as macOS file names have it) shows as two.
        assert_eq!(cluster_label("か\u{3099}"), "U+304B U+3099 か\u{3099}");
        assert_eq!(
            cluster_label("👨\u{200D}👩"),
            "U+1F468 U+200D U+1F469 👨\u{200D}👩"
        );
        // A variation selector, as in an ideographic variation sequence.
        assert_eq!(cluster_label("辻\u{E0100}"), "U+8FBB U+E0100 辻\u{E0100}");
        assert_eq!(cluster_label(" "), "U+0020");
    }

    #[test]
    fn the_cursor_reads_as_the_cluster_after_it_or_the_line_break() {
        assert_eq!(
            after_cursor_label("あい", LineEnding::Lf).as_deref(),
            Some("U+3042 あ")
        );
        assert_eq!(
            after_cursor_label("か\u{3099}き", LineEnding::Lf).as_deref(),
            Some("U+304B U+3099 か\u{3099}")
        );
        assert_eq!(
            after_cursor_label("\nabc", LineEnding::Lf).as_deref(),
            Some("LF")
        );
        assert_eq!(
            after_cursor_label("\r\nabc", LineEnding::Lf).as_deref(),
            Some("CRLF")
        );
        assert_eq!(
            after_cursor_label("\rabc", LineEnding::Lf).as_deref(),
            Some("CR")
        );
        // At the end of the text there is nothing after the cursor.
        assert_eq!(after_cursor_label("", LineEnding::Lf), None);
    }

    #[test]
    fn a_selection_reads_as_its_one_character_or_its_size() {
        assert_eq!(selection_label("", LineEnding::Lf), None);
        assert_eq!(
            selection_label("あ", LineEnding::Lf).as_deref(),
            Some("U+3042 あ")
        );
        assert_eq!(
            selection_label("か\u{3099}", LineEnding::Lf).as_deref(),
            Some("U+304B U+3099 か\u{3099}")
        );
        assert_eq!(
            selection_label("\r\n", LineEnding::Lf).as_deref(),
            Some("CRLF")
        );
        assert_eq!(
            selection_label("あい", LineEnding::Lf).as_deref(),
            Some("2 字（1 行）選択中")
        );
        // Characters as the file is counted (`count`): a last line break starts no line.
        assert_eq!(
            selection_label("あい\nう\n", LineEnding::Lf).as_deref(),
            Some("3 字（2 行）選択中")
        );
        assert_eq!(
            selection_label(&"あ".repeat(1200), LineEnding::Lf).as_deref(),
            Some("1,200 字（1 行）選択中")
        );
    }

    #[test]
    fn a_line_break_reads_as_the_file_has_it() {
        // The editor holds a CRLF file's breaks as "\n"; saving writes them back as CRLF.
        assert_eq!(
            after_cursor_label("\nabc", LineEnding::Crlf).as_deref(),
            Some("CRLF")
        );
        assert_eq!(
            selection_label("\n", LineEnding::Crlf).as_deref(),
            Some("CRLF")
        );
        // A file with both kinds keeps each as it was.
        assert_eq!(
            after_cursor_label("\nabc", LineEnding::Mixed).as_deref(),
            Some("LF")
        );
        assert_eq!(
            after_cursor_label("\r\nabc", LineEnding::Mixed).as_deref(),
            Some("CRLF")
        );
        assert_eq!(
            after_cursor_label("あ", LineEnding::Crlf).as_deref(),
            Some("U+3042 あ")
        );
    }

    #[test]
    fn the_file_format_reads_as_encoding_bom_and_line_breaks() {
        let format = |bom, line_ending| Format { bom, line_ending };
        assert_eq!(format_label(format(false, LineEnding::Lf)), "UTF-8・LF");
        assert_eq!(
            format_label(format(true, LineEnding::Crlf)),
            "UTF-8 BOM・CRLF"
        );
        assert_eq!(
            format_label(format(false, LineEnding::Mixed)),
            "UTF-8・改行が混在"
        );
    }

    #[test]
    fn the_cursor_reads_as_line_and_column() {
        assert_eq!(position_label(12, 5), "12 行、5 列");
    }

    #[test]
    fn a_picture_reads_as_its_size_zoom_and_length() {
        let size = Size {
            width: 1920,
            height: 1080,
        };
        assert_eq!(size_label(size), "1920 × 1080");
        for (zoom, label) in [
            (1.0, "100%"),
            (0.625, "62%"),
            (0.04, "4.0%"),
            (32.0, "3200%"),
        ] {
            assert_eq!(zoom_label(zoom), label);
        }
        for (bytes, label) in [
            (900, "900 バイト"),
            (850 * 1024, "850 KB"),
            (1023 * 1024, "1.0 MB"),
            (1_258_291, "1.2 MB"),
        ] {
            assert_eq!(bytes_label(bytes), label);
        }
    }

    #[test]
    fn paths_under_home_start_with_a_tilde() {
        let home = Some(Path::new("/home/u"));
        assert_eq!(path_label(Path::new("/home/u/a/b.md"), home), "~/a/b.md");
        assert_eq!(path_label(Path::new("/home/u"), home), "~");
        assert_eq!(
            path_label(Path::new("/home/user2/b.md"), home),
            "/home/user2/b.md"
        );
        assert_eq!(path_label(Path::new("/srv/b.md"), home), "/srv/b.md");
        assert_eq!(path_label(Path::new("/srv/b.md"), None), "/srv/b.md");
    }
}
