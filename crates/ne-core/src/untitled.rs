//! Documents that have no file yet: what they are called, and the name offered when one is
//! saved, made from its first heading.

use unicode_segmentation::UnicodeSegmentation as _;

const UNTITLED: &str = "無題";
/// The longest name offered, before its extension. The bytes leave room below the 255 that
/// systems take.
const MOST_LETTERS: usize = 60;
const MOST_BYTES: usize = 180;
/// What some system does not take in a name, or the user could not see to be part of one.
const NOT_IN_NAMES: [char; 9] = ['/', '\\', ':', '*', '?', '"', '<', '>', '|'];
/// A name that starts with one is hidden, or looks like an option or a home folder.
const NOT_FIRST: [char; 4] = ['.', '-', '~', ' '];

/// What the `number`th untitled document is called, from 1.
pub fn label(number: usize) -> String {
    match number {
        0 | 1 => UNTITLED.into(),
        _ => format!("{UNTITLED} {number}"),
    }
}

/// The least number that none of `taken` is.
pub fn next_number(taken: &[usize]) -> usize {
    (1..)
        .find(|number| !taken.contains(number))
        .unwrap_or(usize::MAX)
}

/// The file name to offer for the Markdown `text`.
pub fn markdown_name(text: &str) -> String {
    let name = heading(text).map(|heading| safe(&without_marks(heading)));
    let name = name.filter(|name| !name.is_empty());
    format!("{}.md", name.as_deref().unwrap_or(UNTITLED))
}

/// The file name to offer for plain text.
pub fn text_name() -> String {
    format!("{UNTITLED}.txt")
}

/// The first heading of `text`, but none in code or in the settings before the text.
fn heading(text: &str) -> Option<&str> {
    let mut lines = text.lines().peekable();
    if lines.peek().is_some_and(|line| line.trim_end() == "---")
        && text.lines().skip(1).any(|line| line.trim_end() == "---")
    {
        lines.next();
        lines.find(|line| line.trim_end() == "---");
    }
    let mut fence: Option<&str> = None;
    let mut before = "";
    for line in lines {
        let start = line.trim_start();
        let indented = line.len() - start.len() > 3 || line.starts_with('\t');
        if let Some(open) = fence {
            if start.starts_with(open) && start.trim_end().chars().all(|c| open.starts_with(c)) {
                fence = None;
            }
            continue;
        }
        if indented {
            before = "";
            continue;
        }
        fence = ["```", "~~~"]
            .into_iter()
            .find(|mark| start.starts_with(mark));
        if fence.is_some() {
            before = "";
            continue;
        }
        let level = start.len() - start.trim_start_matches('#').len();
        let rest = &start[level..];
        if (1..=6).contains(&level) && (rest.is_empty() || rest.starts_with([' ', '\t'])) {
            let rest = rest.trim();
            let open = rest.trim_end_matches('#');
            // Marks at the end belong to it if they stand apart.
            let closed = open.is_empty() || open.ends_with([' ', '\t']);
            return Some(if closed { open.trim_end() } else { rest });
        }
        let underline = start.trim_end();
        if !before.is_empty() && !underline.is_empty() && underline.chars().all(|c| c == '=') {
            return Some(before);
        }
        before = start.trim_end();
    }
    None
}

/// `text` as it shows: a link by its words, and nothing of the marks for bold and code.
fn without_marks(text: &str) -> String {
    let mut shown = String::new();
    let mut rest = text;
    while let Some(at) = rest.find(['[', '*', '`', '~', '!']) {
        shown.push_str(&rest[..at]);
        rest = &rest[at..];
        let image = rest.strip_prefix('!').filter(|rest| rest.starts_with('['));
        if let Some((words, after)) = link(image.unwrap_or(rest)) {
            shown.push_str(&without_marks(words));
            rest = after;
        } else if let Some(after) = rest.strip_prefix("~~") {
            rest = after;
        } else {
            let mark = &rest[..1];
            if !matches!(mark, "*" | "`") {
                shown.push_str(mark);
            }
            rest = &rest[1..];
        }
    }
    shown.push_str(rest);
    shown
}

/// The words of the link `text` starts with, and what comes after it.
fn link(text: &str) -> Option<(&str, &str)> {
    let (words, after) = text.strip_prefix('[')?.split_once("](")?;
    let (_, after) = after.split_once(')')?;
    Some((words, after))
}

/// `text` as a name without a folder in it, that shows as what it is on every system.
fn safe(text: &str) -> String {
    let unseen = |c: char| {
        c.is_control()
            || matches!(
                c,
                '\u{61c}' | '\u{200b}' | '\u{200c}' | '\u{200e}' | '\u{200f}' | '\u{feff}'
            )
            || matches!(c, '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}')
    };
    let replaced = |c: char| match c {
        c if NOT_IN_NAMES.contains(&c) => '-',
        c if unseen(c) => ' ',
        c => c,
    };
    let plain: String = text.chars().map(replaced).collect();
    let plain = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut name = String::new();
    for letter in plain
        .trim_start_matches(NOT_FIRST)
        .graphemes(true)
        .take(MOST_LETTERS)
    {
        if name.len() + letter.len() > MOST_BYTES {
            break;
        }
        name.push_str(letter);
    }
    name.trim_end_matches(['.', ' ']).to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn untitled_documents_are_told_apart() {
        assert_eq!(label(1), "無題");
        assert_eq!(label(2), "無題 2");
        assert_eq!(next_number(&[]), 1);
        assert_eq!(next_number(&[1, 3]), 2);
        assert_eq!(next_number(&[2, 1]), 3);
    }

    #[test]
    fn a_name_is_made_from_the_first_heading() {
        for (text, name) in [
            ("# 調査メモ\n\n本文\n", "調査メモ.md"),
            ("本文\n\n## 二番目の大きさ ##\n", "二番目の大きさ.md"),
            ("# C#\n", "C#.md"),
            ("題\n===\n", "題.md"),
            (
                "**重要** でない\n\n# **重要** な [設計](https://a.example/x)\n",
                "重要 な 設計.md",
            ),
            (
                "# ![図](a.png) と `code` と ~~古い~~ 名\n",
                "図 と code と 古い 名.md",
            ),
            ("# snake_case_name\n", "snake_case_name.md"),
            ("# 売上/利益: 2026年度\n", "売上-利益- 2026年度.md"),
            ("# 本当? 5 * 3\n", "本当- 5 3.md"),
        ] {
            assert_eq!(markdown_name(text), name, "{text:?}");
        }
    }

    #[test]
    fn code_and_front_matter_have_no_headings() {
        for (text, name) in [
            ("```sh\n# a comment\n```\n\n# 題\n", "題.md"),
            ("~~~\n# a\n```\n# b\n~~~\n# 題\n", "題.md"),
            ("    # code\n\n# 題\n", "題.md"),
            ("---\n# a setting\ntitle: x\n---\n# 題\n", "題.md"),
            ("---\n\n# 題\n", "題.md"),
            ("#タグ\n", "無題.md"),
            ("####### 七つ\n", "無題.md"),
            ("", "無題.md"),
        ] {
            assert_eq!(markdown_name(text), name, "{text:?}");
        }
    }

    #[test]
    fn a_name_hides_nothing_and_leads_nowhere() {
        for (text, name) in [
            ("# ../../etc/passwd\n", "etc-passwd.md"),
            ("# .bashrc\n", "bashrc.md"),
            ("# -rf ~\n", "rf ~.md"),
            ("# ...\n", "無題.md"),
            ("#\n", "無題.md"),
            ("# a\u{202e}gpj.exe\n", "a gpj.exe.md"),
            ("# a\u{200b}b\u{7}c\n", "a b c.md"),
            ("# 終わり...\n", "終わり.md"),
        ] {
            assert_eq!(markdown_name(text), name, "{text:?}");
        }
    }

    #[test]
    fn a_long_name_is_cut_between_letters() {
        let name = markdown_name(&format!("# {}\n", "長".repeat(100)));
        assert_eq!(name, format!("{}.md", "長".repeat(60)));
        let family = "👨‍👩‍👧";
        let name = markdown_name(&format!("# {}\n", family.repeat(30)));
        assert_eq!(
            name,
            format!("{}.md", family.repeat(MOST_BYTES / family.len()))
        );
    }
}
