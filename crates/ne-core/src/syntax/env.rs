//! `.env` files, as dotenv and Docker Compose read them.
//!
//! The rules for shell scripts do not fit: a value such as `it's` is a value here, and an
//! open quote there.

use super::{Part, Parts, Span, blanks};

pub fn parts(text: &str) -> Vec<Span> {
    let mut parts = Parts::default();
    let mut at = 0;
    while at < text.len() {
        let end = entry(text, at, &mut parts);
        at = text[end..]
            .find('\n')
            .map_or(text.len(), |newline| end + newline + 1);
    }
    parts.0
}

/// Read the entry of the line that starts at `at`. Returns where in its last line it ends:
/// a value in quotes may take several.
fn entry(text: &str, at: usize, parts: &mut Parts) -> usize {
    let end = end_of_line(text, at);
    let mut at = at + blanks(&text[at..end]);
    if text[at..end].starts_with('#') {
        parts.add(Part::Comment, at..end);
        return end;
    }
    let after = text[at..end].strip_prefix("export");
    if let Some(gap) = after.map(blanks).filter(|gap| *gap > 0) {
        let word = at + "export".len();
        parts.add(Part::Keyword, at..word);
        at = word + gap;
    }
    let key = at..at + key_len(&text[at..end]);
    let equals = key.end + blanks(&text[key.end..end]);
    if key.is_empty() || !text[equals..end].starts_with('=') {
        return end;
    }
    parts.add(Part::Key, key);
    let value = equals + 1 + blanks(&text[equals + 1..end]);
    if let Some(close) = quoted(text, value) {
        parts.add(Part::Value, value..close);
        let end = end_of_line(text, close);
        comment(text, close, end, parts);
        return end;
    }
    let comment_at = (value..end)
        .find(|&at| text.as_bytes()[at] == b'#' && blank_before(text, at))
        .unwrap_or(end);
    let value_end = value + text[value..comment_at].trim_end().len();
    parts.add(Part::Value, value..value_end);
    parts.add(Part::Comment, comment_at..end);
    end
}

fn end_of_line(text: &str, at: usize) -> usize {
    let rest = &text[at..];
    let line = rest.split('\n').next().unwrap_or(rest);
    at + line.strip_suffix('\r').unwrap_or(line).len()
}

fn key_len(text: &str) -> usize {
    if text.starts_with(|first: char| first.is_ascii_digit()) {
        return 0;
    }
    text.find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-')))
        .unwrap_or(text.len())
}

/// The end of a value in quotes that starts at `at`, which may be some lines on. A quote
/// that something follows is not the closing one: the value is taken as not quoted then,
/// so that one forgotten quote does not color the rest of the file.
fn quoted(text: &str, at: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let quote = *bytes
        .get(at)
        .filter(|byte| matches!(byte, b'"' | b'\'' | b'`'))?;
    let mut close = at + 1;
    while *bytes.get(close)? != quote {
        close += if quote == b'"' && bytes[close] == b'\\' {
            2
        } else {
            1
        };
    }
    let after = close + 1;
    let rest = &text[after..end_of_line(text, after)];
    let gap = blanks(rest);
    let ends = gap == rest.len() || (gap > 0 && rest[gap..].starts_with('#'));
    ends.then_some(after)
}

fn comment(text: &str, at: usize, end: usize, parts: &mut Parts) {
    let start = at + blanks(&text[at..end]);
    if text[start..end].starts_with('#') {
        parts.add(Part::Comment, start..end);
    }
}

fn blank_before(text: &str, at: usize) -> bool {
    matches!(text.as_bytes()[at - 1], b' ' | b'\t')
}

#[cfg(test)]
mod tests {
    use super::super::told;
    use super::Part::*;

    fn parts(text: &str) -> Vec<(&str, super::Part)> {
        told(text, super::parts(text))
    }

    #[test]
    fn keys_values_and_comments() {
        assert_eq!(
            parts(
                "# 接続先\nexport API_URL=https://example.com/#top # 本番\r\nEMPTY=\nPORT = 8080\n"
            ),
            [
                ("# 接続先", Comment),
                ("export", Keyword),
                ("API_URL", Key),
                ("https://example.com/#top", Value),
                ("# 本番", Comment),
                ("EMPTY", Key),
                ("PORT", Key),
                ("8080", Value),
            ]
        );
    }

    #[test]
    fn an_apostrophe_does_not_run_into_the_next_lines() {
        assert_eq!(
            parts("A=it's here\nB='open\nC='x'\n"),
            [
                ("A", Key),
                ("it's here", Value),
                ("B", Key),
                ("'open", Value),
                ("C", Key),
                ("'x'", Value),
            ]
        );
    }

    #[test]
    fn a_value_in_quotes_may_take_several_lines() {
        assert_eq!(
            parts("KEY=\"-----BEGIN\nabcd==\n#x\n-----END\" # 鍵\nNEXT=\"a \\\" b\"\n"),
            [
                ("KEY", Key),
                ("\"-----BEGIN\nabcd==\n#x\n-----END\"", Value),
                ("# 鍵", Comment),
                ("NEXT", Key),
                ("\"a \\\" b\"", Value),
            ]
        );
    }

    #[test]
    fn a_line_that_is_no_entry_has_no_colors() {
        assert_eq!(parts("just words\n1A=2\nexportA\n=x\n"), []);
    }
}
