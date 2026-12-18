//! Strict UTF-8 text, and the byte-level shape it was stored in.
//!
//! The editor works on text with `\n` line endings. [`Format`] remembers what the
//! file had (a BOM, CRLF line endings) so saving writes it back in the same shape.
//! Files with mixed line endings are kept byte for byte: nothing is normalized.

use std::fmt;

const BOM: &[u8] = b"\xEF\xBB\xBF";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineEnding {
    Lf,
    Crlf,
    /// Both kinds appear. The text keeps its `\r\n` and `\n` as they were.
    Mixed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Format {
    pub bom: bool,
    pub line_ending: LineEnding,
}

impl Default for Format {
    fn default() -> Self {
        Self {
            bom: false,
            line_ending: LineEnding::Lf,
        }
    }
}

/// File contents as the editor sees them, with the shape to restore on save.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decoded {
    pub text: String,
    pub format: Format,
}

/// The bytes are not UTF-8. Such files are shown as an error and never saved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotUtf8 {
    /// Offset of the first invalid byte in the file, counting any BOM.
    pub offset: usize,
}

impl fmt::Display for NotUtf8 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "UTF-8 ではありません（{} バイト目）", self.offset)
    }
}

impl std::error::Error for NotUtf8 {}

pub fn decode(bytes: &[u8]) -> Result<Decoded, NotUtf8> {
    let (bom, body) = match bytes.strip_prefix(BOM) {
        Some(body) => (true, body),
        None => (false, bytes),
    };
    let text = std::str::from_utf8(body).map_err(|error| NotUtf8 {
        offset: error.valid_up_to() + if bom { BOM.len() } else { 0 },
    })?;
    let line_ending = line_ending_of(text);
    let text = match line_ending {
        LineEnding::Crlf => text.replace("\r\n", "\n"),
        LineEnding::Lf | LineEnding::Mixed => text.to_owned(),
    };
    Ok(Decoded {
        text,
        format: Format { bom, line_ending },
    })
}

pub fn encode(text: &str, format: Format) -> Vec<u8> {
    let body = match format.line_ending {
        LineEnding::Crlf => text.replace('\n', "\r\n"),
        LineEnding::Lf | LineEnding::Mixed => text.to_owned(),
    };
    let mut bytes = Vec::with_capacity(body.len() + BOM.len());
    if format.bom {
        bytes.extend_from_slice(BOM);
    }
    bytes.extend_from_slice(body.as_bytes());
    bytes
}

fn line_ending_of(text: &str) -> LineEnding {
    let crlf = text.matches("\r\n").count();
    let lf = text.matches('\n').count() - crlf;
    match (crlf, lf) {
        (0, _) => LineEnding::Lf,
        (_, 0) => LineEnding::Crlf,
        _ => LineEnding::Mixed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round_trip(bytes: &[u8]) {
        let decoded = decode(bytes).expect("valid UTF-8");
        assert_eq!(
            encode(&decoded.text, decoded.format),
            bytes,
            "{:?}",
            String::from_utf8_lossy(bytes)
        );
    }

    #[test]
    fn plain_lf_text_is_unchanged() {
        let decoded = decode("一行目\n二行目\n".as_bytes()).unwrap();
        assert_eq!(decoded.text, "一行目\n二行目\n");
        assert_eq!(
            decoded.format,
            Format {
                bom: false,
                line_ending: LineEnding::Lf
            }
        );
    }

    #[test]
    fn crlf_is_edited_as_lf_and_saved_as_crlf() {
        let decoded = decode(b"a\r\nb\r\n").unwrap();
        assert_eq!(decoded.text, "a\nb\n");
        assert_eq!(decoded.format.line_ending, LineEnding::Crlf);
        assert_eq!(encode("a\nb\nc", decoded.format), b"a\r\nb\r\nc");
    }

    #[test]
    fn bom_is_hidden_from_the_editor_and_restored() {
        let decoded = decode(b"\xEF\xBB\xBFkey=value\n").unwrap();
        assert_eq!(decoded.text, "key=value\n");
        assert!(decoded.format.bom);
        assert_eq!(
            encode(&decoded.text, decoded.format),
            b"\xEF\xBB\xBFkey=value\n"
        );
    }

    #[test]
    fn mixed_line_endings_are_kept_byte_for_byte() {
        let decoded = decode(b"a\r\nb\nc\r\n").unwrap();
        assert_eq!(decoded.format.line_ending, LineEnding::Mixed);
        assert_eq!(decoded.text, "a\r\nb\nc\r\n");
    }

    #[test]
    fn shapes_round_trip_exactly() {
        for bytes in [
            &b""[..],
            b"no newline at end",
            b"ends with newline\n",
            b"\r\n",
            b"\xEF\xBB\xBF",
            b"\xEF\xBB\xBFa\r\nb",
            b"a\r\nb\nc",
            b"lone \r carriage return\n",
            "日本語\r\nテキスト\r\n".as_bytes(),
        ] {
            round_trip(bytes);
        }
    }

    #[test]
    fn invalid_utf8_reports_where_it_breaks() {
        assert_eq!(decode(b"ok\xFF"), Err(NotUtf8 { offset: 2 }));
        assert_eq!(decode(b"\xEF\xBB\xBFok\xC3"), Err(NotUtf8 { offset: 5 }));
        // Shift_JIS for "日本".
        assert!(decode(b"\x93\xFA\x96\x7B").is_err());
    }
}
