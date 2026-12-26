//! Dockerfiles: instructions, their options, text in quotes and variables. The commands of
//! a `RUN` are the shell's, and are not taken apart further.

use std::collections::VecDeque;

use super::{Part, Parts, Span, blanks, lines};

const INSTRUCTIONS: &[&str] = &[
    "ADD",
    "ARG",
    "CMD",
    "COPY",
    "ENTRYPOINT",
    "ENV",
    "EXPOSE",
    "FROM",
    "HEALTHCHECK",
    "LABEL",
    "MAINTAINER",
    "ONBUILD",
    "RUN",
    "SHELL",
    "STOPSIGNAL",
    "USER",
    "VOLUME",
    "WORKDIR",
];

/// The end of a here-document that is being read.
struct Heredoc<'a> {
    end: &'a str,
    /// Written `<<-`: the line that ends it may be indented by tabs.
    tabs: bool,
}

pub fn parts(text: &str) -> Vec<Span> {
    let mut parts = Parts::default();
    let mut escape = '\\';
    // Directives such as `# escape=` only count before anything else.
    let mut directives = true;
    let mut heredocs: VecDeque<Heredoc> = VecDeque::new();
    // The instruction whose line goes on in the next one.
    let mut open: Option<&'static str> = None;
    for (start, line) in lines(text) {
        if let Some(heredoc) = heredocs.front() {
            let words = if heredoc.tabs {
                line.trim_start_matches('\t')
            } else {
                line
            };
            if words == heredoc.end {
                heredocs.pop_front();
            }
            continue;
        }
        let at = start + blanks(line);
        let end = start + line.trim_end().len();
        if at >= end {
            directives = false;
            continue;
        }
        let words = &text[at..end];
        if let Some(comment) = words.strip_prefix('#') {
            parts.add(Part::Comment, at..end);
            match directive(comment).filter(|_| directives) {
                Some(("escape", "`")) => escape = '`',
                Some(_) => {}
                None => directives = false,
            }
            continue;
        }
        directives = false;
        let goes_on = words.ends_with(escape);
        let (instruction, at) = match open {
            Some(instruction) => (instruction, at),
            None => match first_instruction(text, at, end, &mut parts) {
                Some(found) => found,
                None => continue,
            },
        };
        arguments(
            text,
            at,
            end,
            instruction,
            open.is_none(),
            &mut parts,
            &mut heredocs,
        );
        open = goes_on.then_some(instruction);
    }
    parts.0
}

/// `name=value` of a comment that may be a directive.
fn directive(comment: &str) -> Option<(&str, &str)> {
    let (name, value) = comment.split_once('=')?;
    let name = name.trim();
    let is_name = !name.is_empty() && name.bytes().all(|byte| byte.is_ascii_alphabetic());
    is_name.then_some((name, value.trim()))
}

fn instruction(word: &str) -> Option<&'static str> {
    INSTRUCTIONS
        .iter()
        .find(|name| name.eq_ignore_ascii_case(word))
        .copied()
}

fn word_end(text: &str, at: usize, end: usize) -> usize {
    text[at..end]
        .find([' ', '\t'])
        .map_or(end, |length| at + length)
}

/// The instruction at `at` and where its arguments start. `ONBUILD` has another one as its
/// argument.
fn first_instruction(
    text: &str,
    mut at: usize,
    end: usize,
    parts: &mut Parts,
) -> Option<(&'static str, usize)> {
    loop {
        let word = at..word_end(text, at, end);
        let name = instruction(&text[word.clone()])?;
        parts.add(Part::Keyword, word.clone());
        at = word.end + blanks(&text[word.end..end]);
        if name != "ONBUILD" || at >= end {
            return Some((name, at));
        }
    }
}

fn arguments<'a>(
    text: &'a str,
    mut at: usize,
    end: usize,
    instruction: &str,
    mut options: bool,
    parts: &mut Parts,
    heredocs: &mut VecDeque<Heredoc<'a>>,
) {
    let bytes = text.as_bytes();
    // Looked for once: each of many `${` without an end would search the rest of the line.
    let last_brace = text[at..end].rfind('}').map(|length| at + length);
    let mut word_starts = true;
    while at < end {
        let rest = &text[at..end];
        if word_starts && !matches!(bytes[at], b' ' | b'\t') {
            let word = &text[at..word_end(text, at, end)];
            if options && word.starts_with("--") {
                let name = word.split('=').next().unwrap_or(word).len();
                parts.add(Part::Option, at..at + name);
                at += name;
                word_starts = false;
                continue;
            }
            options = false;
            let keyword = match instruction {
                "FROM" => word.eq_ignore_ascii_case("AS"),
                "HEALTHCHECK" => {
                    word.eq_ignore_ascii_case("CMD") || word.eq_ignore_ascii_case("NONE")
                }
                _ => false,
            };
            if keyword {
                parts.add(Part::Keyword, at..at + word.len());
                at += word.len();
                word_starts = false;
                continue;
            }
        }
        word_starts = matches!(bytes[at], b' ' | b'\t');
        let length = match bytes[at] {
            b'"' | b'\'' => quoted(rest).inspect(|&length| {
                parts.add(Part::Value, at..at + length);
            }),
            b'$' => variable(rest, last_brace > Some(at)).inspect(|&length| {
                parts.add(Part::Variable, at..at + length);
            }),
            // Escaped: neither a quote nor a variable starts here.
            b'\\' => rest.chars().nth(1).map(|next| 1 + next.len_utf8()),
            b'<' if matches!(instruction, "ADD" | "COPY" | "RUN") => heredoc(rest).map(|found| {
                let (heredoc, length) = found;
                heredocs.push_back(heredoc);
                length
            }),
            _ => None,
        };
        at += length.unwrap_or_else(|| rest.chars().next().map_or(1, char::len_utf8));
    }
}

/// The length of text in quotes that closes in the same line. An apostrophe that does not
/// is none.
fn quoted(rest: &str) -> Option<usize> {
    let bytes = rest.as_bytes();
    let mut at = 1;
    while *bytes.get(at)? != bytes[0] {
        at += if bytes[0] == b'"' && bytes[at] == b'\\' {
            2
        } else {
            1
        };
    }
    Some(at + 1)
}

/// The length of `$NAME` or `${NAME...}`. `closes`: a `}` comes later in the line.
fn variable(rest: &str, closes: bool) -> Option<usize> {
    if rest.starts_with("${") {
        return closes.then(|| rest.find('}'))?.map(|close| close + 1);
    }
    let name = rest[1..]
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(rest.len() - 1);
    (name > 0).then_some(1 + name)
}

/// A here-document that starts here (`<<EOF`, `<<-"EOF"`), and the length of that.
fn heredoc(rest: &str) -> Option<(Heredoc<'_>, usize)> {
    let after = rest.strip_prefix("<<")?;
    let (tabs, after) = match after.strip_prefix('-') {
        Some(after) => (true, after),
        None => (false, after),
    };
    let quote = after.chars().next().filter(|c| matches!(c, '"' | '\''));
    let name = &after[quote.map_or(0, char::len_utf8)..];
    let length = name
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(name.len());
    let (end, left) = name.split_at(length);
    let left = match quote {
        Some(quote) => left.strip_prefix(quote)?,
        None => left,
    };
    // `1<<2` is arithmetic.
    let is_name = end.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_');
    is_name.then_some((Heredoc { end, tabs }, rest.len() - left.len()))
}

#[cfg(test)]
mod tests {
    use super::super::told;
    use super::Part::*;

    fn parts(text: &str) -> Vec<(&str, super::Part)> {
        told(text, super::parts(text))
    }

    #[test]
    fn instructions_options_text_and_variables() {
        assert_eq!(
            parts(
                "# syntax=docker/dockerfile:1\nFROM --platform=$ARCH rust:1 AS build\ncopy --from=build /a /b\nENV NAME=\"日本語\" DIR=${HOME:-/root}\n"
            ),
            [
                ("# syntax=docker/dockerfile:1", Comment),
                ("FROM", Keyword),
                ("--platform", Option),
                ("$ARCH", Variable),
                ("AS", Keyword),
                ("copy", Keyword),
                ("--from", Option),
                ("ENV", Keyword),
                ("\"日本語\"", Value),
                ("${HOME:-/root}", Variable),
            ]
        );
    }

    #[test]
    fn a_line_that_goes_on_does_not_start_an_instruction() {
        assert_eq!(
            parts("RUN apt-get update \\\n  # 必要なもの\n  && run it's \\\n  --user x\nUSER me\n"),
            [
                ("RUN", Keyword),
                ("# 必要なもの", Comment),
                ("USER", Keyword),
            ]
        );
    }

    #[test]
    fn a_here_document_is_left_alone() {
        assert_eq!(
            parts(
                "RUN <<-'EOF' cat\nFROM \"x\"\n# not a comment\n\tEOF\nCMD [\"a\"]\nRUN echo $((1<<2))\nUSER x\n"
            ),
            [
                ("RUN", Keyword),
                ("CMD", Keyword),
                ("\"a\"", Value),
                ("RUN", Keyword),
                ("USER", Keyword),
            ]
        );
    }

    #[test]
    fn instructions_within_instructions() {
        assert_eq!(
            parts("ONBUILD RUN make\nHEALTHCHECK --interval=5s CMD curl x\nHEALTHCHECK NONE\n"),
            [
                ("ONBUILD", Keyword),
                ("RUN", Keyword),
                ("HEALTHCHECK", Keyword),
                ("--interval", Option),
                ("CMD", Keyword),
                ("HEALTHCHECK", Keyword),
                ("NONE", Keyword),
            ]
        );
    }

    #[test]
    fn the_escape_directive_changes_what_goes_on() {
        assert_eq!(
            parts("# escape=`\nRUN dir `\n  USER\nCOPY a c:\\\nUSER x\n"),
            [
                ("# escape=`", Comment),
                ("RUN", Keyword),
                ("COPY", Keyword),
                ("USER", Keyword),
            ]
        );
    }

    #[test]
    fn a_line_without_an_instruction_has_no_colors() {
        assert_eq!(parts("hello \"x\" $Y\n"), []);
    }

    /// Each change to the text reads all of it, while the user waits: the time may only grow
    /// with the text's length. If it grew with the square, these would take a minute.
    #[test]
    fn what_is_never_closed_does_not_take_long() {
        let start = std::time::Instant::now();
        let many = |piece: &str| piece.repeat(2 * 1024 * 1024 / piece.len());
        assert_eq!(parts(&format!("RUN {}", many("${"))), [("RUN", Keyword)]);
        let heredocs = format!("RUN {}\n{}", many("<<a "), many("a\n"));
        assert_eq!(parts(&heredocs), [("RUN", Keyword)]);
        assert!(start.elapsed().as_secs() < 10, "{:?}", start.elapsed());
    }

    #[test]
    fn a_variable_ends_at_its_own_brace() {
        assert_eq!(
            parts("RUN a} ${b} ${c\n"),
            [("RUN", Keyword), ("${b}", Variable)]
        );
    }
}
