//! Keeping the cursor in place when the text under it is replaced.

/// The offset in `new` on the same line and column as `offset` in `old`. The column
/// counts characters, so it holds in Japanese text. A shorter line puts it at the
/// line's end; a line that is gone puts it at the end of the text. `offset` is a
/// byte offset, clamped to `old` and to a character boundary.
pub fn carry(old: &str, offset: usize, new: &str) -> usize {
    let mut offset = offset.min(old.len());
    while !old.is_char_boundary(offset) {
        offset -= 1;
    }
    let before = &old[..offset];
    let line = before.matches('\n').count();
    let line_start = before.rfind('\n').map_or(0, |newline| newline + 1);
    let column = before[line_start..].chars().count();
    let Some(start) = nth_line_start(new, line) else {
        return new.len();
    };
    let rest = &new[start..];
    let text = &rest[..rest.find('\n').unwrap_or(rest.len())];
    start
        + text
            .char_indices()
            .nth(column)
            .map_or(text.len(), |(index, _)| index)
}

/// Where line `line` (from 0) of `text` starts, if it has that many lines.
fn nth_line_start(text: &str, line: usize) -> Option<usize> {
    if line == 0 {
        return Some(0);
    }
    text.match_indices('\n')
        .nth(line - 1)
        .map(|(newline, _)| newline + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The offset of `marker` in `text`.
    fn at(text: &str, marker: &str) -> usize {
        text.find(marker).unwrap()
    }

    #[test]
    fn same_line_and_column() {
        let old = "one\ntwo\nthree\n";
        let new = "ONE\nTWO\nTHREE\n";
        assert_eq!(carry(old, at(old, "wo"), new), at(new, "WO"));
    }

    #[test]
    fn column_counts_characters_not_bytes() {
        let old = "ab\nxyz\n";
        let new = "あい\n日本語\n";
        // Line 1, column 2 ("z").
        assert_eq!(carry(old, at(old, "z"), new), at(new, "語"));
    }

    #[test]
    fn shorter_line_puts_it_at_the_end_of_the_line() {
        let old = "short\nlong line\nend\n";
        let new = "short\nlo\nend\n";
        assert_eq!(carry(old, at(old, "line"), new), at(new, "\nend"));
    }

    #[test]
    fn a_line_that_is_gone_puts_it_at_the_end() {
        let old = "1\n2\n3\n4 four\n";
        let new = "1\n2 two";
        assert_eq!(carry(old, at(old, "four"), new), new.len());
        assert_eq!(carry(old, at(old, "four"), ""), 0);
    }

    #[test]
    fn start_and_end() {
        let old = "abc\ndef";
        let new = "xyz\nuvw";
        assert_eq!(carry(old, 0, new), 0);
        assert_eq!(carry(old, old.len(), new), new.len());
    }

    #[test]
    fn offset_past_the_end_or_inside_a_character_is_clamped() {
        let old = "日本";
        assert_eq!(carry(old, 99, "あいう"), "あい".len());
        // Inside "本" counts as before it: column 1.
        assert_eq!(carry(old, 4, "あいう"), "あ".len());
    }

    #[test]
    fn crlf_is_not_seen_here() {
        // Documents hold `\n` line endings (or keep `\r\n` as text when mixed); a `\r`
        // is just a character on its line.
        let old = "a\r\nbc";
        let new = "a\r\nbd";
        assert_eq!(carry(old, at(old, "c"), new), at(new, "d"));
    }
}
