//! What is told in a terminal, or in a log: names and texts of others must not act on it.

/// `text` for a terminal. What could move the cursor, change colors or turn the direction of
/// the text around becomes a mark; its lines stay lines.
pub fn lines(text: &str) -> String {
    text.chars()
        .map(|char| if char == '\n' { char } else { plain(char) })
        .collect()
}

/// [`lines`] for what is to be one line, such as one with a file's name in it.
pub fn line(text: &str) -> String {
    text.chars().map(plain).collect()
}

fn plain(char: char) -> char {
    let acts = char.is_control()
        // Line and paragraph separators, and the marks that turn text around.
        || matches!(char, '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{2028}'..='\u{202E}' | '\u{2066}'..='\u{2069}');
    if acts { '\u{FFFD}' } else { char }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_do_not_act_on_the_terminal() {
        assert_eq!(line("週報 (1).md"), "週報 (1).md");
        assert_eq!(line("a\nb\r\u{1b}[31mc\u{9b}d"), "a�b��[31mc�d");
        assert_eq!(line("a\u{202E}lmth.exe\u{2028}"), "a�lmth.exe�");
        assert_eq!(line("a\u{061C}b\u{200E}c\u{200F}"), "a�b�c�");
        // Emoji are joined by this one.
        assert_eq!(line("👩\u{200D}💻"), "👩\u{200D}💻");
    }

    #[test]
    fn a_text_keeps_its_lines_only() {
        assert_eq!(lines("a\n\u{1b}]0;b\u{7}\n"), "a\n�]0;b�\n");
    }
}
