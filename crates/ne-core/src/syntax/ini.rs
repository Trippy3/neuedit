//! INI files: sections, keys and values.
//!
//! Only a line that starts with `#` or `;` is a comment. After a value some programs take
//! them for one and others do not, so there they are part of the value.

use super::{Continued, Part, Parts, Span, blanks, lines};

pub fn parts(text: &str, continued: Continued) -> Vec<Span> {
    let mut parts = Parts::default();
    // How far the last key was indented, and whether its line ended in a backslash.
    let mut key_indent = None;
    let mut goes_on = false;
    for (start, line) in lines(text) {
        let indent = blanks(line);
        let at = start + indent;
        let end = start + line.trim_end().len();
        if at >= end {
            goes_on = false;
            continue;
        }
        let words = &text[at..end];
        let value_goes_on = match continued {
            Continued::Backslash => goes_on,
            Continued::Indented => key_indent.is_some_and(|key| indent > key),
        };
        if words.starts_with(['#', ';']) {
            parts.add(Part::Comment, at..end);
            continue;
        }
        goes_on = words.ends_with('\\');
        if value_goes_on {
            parts.add(Part::Value, at..end);
        } else if words.starts_with('[') {
            if let Some(close) = words.rfind(']') {
                parts.add(Part::Heading, at..at + close + 1);
            }
            key_indent = None;
        } else if let Some(sign) = words.find(['=', ':']) {
            parts.add(Part::Key, at..at + words[..sign].trim_end().len());
            let value = at + sign + 1;
            parts.add(Part::Value, value + blanks(&text[value..end])..end);
            key_indent = Some(indent);
        }
    }
    parts.0
}

#[cfg(test)]
mod tests {
    use super::super::told;
    use super::Continued::*;
    use super::Part::*;

    fn parts(text: &str, continued: super::Continued) -> Vec<(&str, super::Part)> {
        told(text, super::parts(text, continued))
    }

    #[test]
    fn sections_keys_values_and_comments() {
        assert_eq!(
            parts(
                "; 設定\n[tool:pytest]\nname = 日本語 ; not a comment\nurl: x=1\nflag\n",
                Indented
            ),
            [
                ("; 設定", Comment),
                ("[tool:pytest]", Heading),
                ("name", Key),
                ("日本語 ; not a comment", Value),
                ("url", Key),
                ("x=1", Value),
            ]
        );
    }

    #[test]
    fn an_indented_line_goes_on_with_the_value() {
        assert_eq!(
            parts(
                "[options]\ninstall_requires =\n    numpy>=1.0\n    # 補足\n\n    rich\nzip = no\n",
                Indented
            ),
            [
                ("[options]", Heading),
                ("install_requires", Key),
                ("numpy>=1.0", Value),
                ("# 補足", Comment),
                ("rich", Value),
                ("zip", Key),
                ("no", Value),
            ]
        );
    }

    #[test]
    fn in_git_and_systemd_files_a_backslash_goes_on() {
        assert_eq!(
            parts(
                "[remote \"origin\"]\n\turl = a\n\t  fetch = b\n[Service]\nExecStart=run \\\n  --name=x\nUser=me\n",
                Backslash
            ),
            [
                ("[remote \"origin\"]", Heading),
                ("url", Key),
                ("a", Value),
                ("fetch", Key),
                ("b", Value),
                ("[Service]", Heading),
                ("ExecStart", Key),
                ("run \\", Value),
                ("--name=x", Value),
                ("User", Key),
                ("me", Value),
            ]
        );
    }
}
