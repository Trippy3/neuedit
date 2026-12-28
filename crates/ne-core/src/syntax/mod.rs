//! What a file's text is colored as, judged by its name.
//!
//! This is only about colors. How a file opens is [`crate::kind`]'s: a file that is not
//! known here opens and saves the same, without colors. Wrong colors mislead about what is
//! a comment and where a value ends, so names used for several formats (`.conf`, `.cfg`)
//! are left out.
//!
//! Most syntaxes are parsed by grammars, in the app. The few without a grammar that fits
//! are read here ([`Syntax::parts`]).

use std::ops::Range;
use std::path::Path;

use crate::kind::FileKind;

mod dockerfile;
mod env;
pub mod fence;
mod ini;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Syntax {
    Bash,
    C,
    Css,
    Diff,
    Dockerfile,
    Env,
    Go,
    Html,
    Ini(Continued),
    JavaScript,
    Json,
    Make,
    Markdown,
    Python,
    Rust,
    Toml,
    /// JSX too: the rules for JavaScript leave its tags without colors.
    Tsx,
    TypeScript,
    Yaml,
}

/// How a value goes on in the next line of an INI file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Continued {
    /// Where the next line is indented more than the key, as Python's configparser has it.
    Indented,
    /// After a backslash, as in Git's and systemd's files, where keys may be indented.
    Backslash,
}

/// What a piece of text is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Comment,
    Heading,
    Key,
    Keyword,
    Option,
    Value,
    Variable,
}

/// Bytes of the text and what they are. What no span covers has no color.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
    pub range: Range<usize>,
    pub part: Part,
}

impl Syntax {
    pub fn from_path(path: &Path) -> Option<Self> {
        match FileKind::from_path(path) {
            FileKind::Markdown => return Some(Syntax::Markdown),
            // Tags and attributes look the same.
            FileKind::Html | FileKind::Svg => return Some(Syntax::Html),
            FileKind::Picture | FileKind::Text => {}
        }
        let name = path.file_name()?.to_str()?.to_ascii_lowercase();
        let extension = Path::new(&name).extension().and_then(|ext| ext.to_str());
        Self::from_name(&name)
            .or_else(|| extension.and_then(Self::from_extension))
            .or_else(|| Self::from_start(&name))
    }

    /// Files known by their whole name, in lowercase.
    fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            ".bash_aliases" | ".bash_login" | ".bash_logout" | ".bash_profile" | ".bashrc"
            | ".envrc" | ".profile" => Syntax::Bash,
            "containerfile" | "dockerfile" => Syntax::Dockerfile,
            ".env" => Syntax::Env,
            ".coveragerc" | ".flake8" | ".pylintrc" | "setup.cfg" => {
                Syntax::Ini(Continued::Indented)
            }
            ".editorconfig" | ".gitconfig" | ".gitmodules" => Syntax::Ini(Continued::Backslash),
            "composer.lock" | "flake.lock" | "pipfile.lock" => Syntax::Json,
            "gnumakefile" | "makefile" => Syntax::Make,
            "cargo.lock" | "pipfile" | "poetry.lock" | "uv.lock" => Syntax::Toml,
            _ => return None,
        })
    }

    fn from_extension(extension: &str) -> Option<Self> {
        Some(match extension {
            "bash" | "sh" => Syntax::Bash,
            "c" | "h" => Syntax::C,
            "css" => Syntax::Css,
            "diff" | "patch" => Syntax::Diff,
            "containerfile" | "dockerfile" => Syntax::Dockerfile,
            "env" => Syntax::Env,
            "go" => Syntax::Go,
            "ini" => Syntax::Ini(Continued::Indented),
            "desktop" | "service" | "socket" | "timer" => Syntax::Ini(Continued::Backslash),
            "cjs" | "js" | "mjs" => Syntax::JavaScript,
            "geojson" | "ipynb" | "json" | "jsonc" | "jsonl" | "ndjson" | "webmanifest" => {
                Syntax::Json
            }
            "mk" => Syntax::Make,
            "py" | "pyi" | "pyw" => Syntax::Python,
            "rs" => Syntax::Rust,
            "toml" => Syntax::Toml,
            "jsx" | "tsx" => Syntax::Tsx,
            "cts" | "mts" | "ts" => Syntax::TypeScript,
            "yaml" | "yml" => Syntax::Yaml,
            _ => return None,
        })
    }

    /// `.env.local` and `Dockerfile.dev`, whatever comes after the dot.
    fn from_start(name: &str) -> Option<Self> {
        if name.starts_with(".env.") {
            Some(Syntax::Env)
        } else if name.starts_with("dockerfile.") || name.starts_with("containerfile.") {
            Some(Syntax::Dockerfile)
        } else {
            None
        }
    }

    /// The parts of `text`, in order and apart from each other, for a syntax that is read
    /// here. `None`: a grammar parses it.
    pub fn parts(self, text: &str) -> Option<Vec<Span>> {
        match self {
            Syntax::Dockerfile => Some(dockerfile::parts(text)),
            Syntax::Env => Some(env::parts(text)),
            Syntax::Ini(continued) => Some(ini::parts(text, continued)),
            _ => None,
        }
    }
}

/// Puts the spans of a text together from its lines.
#[derive(Default)]
struct Parts(Vec<Span>);

impl Parts {
    fn add(&mut self, part: Part, range: Range<usize>) {
        if !range.is_empty() {
            self.0.push(Span { range, part });
        }
    }
}

/// The lines of `text` with the byte each starts at, without their line ends.
fn lines(text: &str) -> impl Iterator<Item = (usize, &str)> {
    let mut at = 0;
    text.split_inclusive('\n').map(move |line| {
        let start = at;
        at += line.len();
        (start, line.trim_end_matches(['\n', '\r']))
    })
}

/// How many bytes of blanks `text` starts with.
fn blanks(text: &str) -> usize {
    text.len() - text.trim_start_matches([' ', '\t']).len()
}

/// [`Syntax::parts`] as pairs of what is colored and as what, for tests.
#[cfg(test)]
fn told(text: &str, spans: Vec<Span>) -> Vec<(&str, Part)> {
    let mut end = 0;
    for span in &spans {
        assert!(end <= span.range.start, "out of order: {span:?}");
        end = span.range.end;
    }
    spans
        .into_iter()
        .map(|span| (&text[span.range], span.part))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(name: &str) -> Option<Syntax> {
        Syntax::from_path(&Path::new("/some.py/folder").join(name))
    }

    #[test]
    fn the_name_tells_the_syntax() {
        for (names, syntax) in [
            (&["a.toml", "Cargo.lock", "uv.lock"][..], Syntax::Toml),
            (&["a.json", "tsconfig.jsonc", "log.jsonl"], Syntax::Json),
            (&["a.yaml", "a.YML"], Syntax::Yaml),
            (&["a.py", "a.pyi"], Syntax::Python),
            (&["a.rs"], Syntax::Rust),
            (&["a.js", "a.mjs"], Syntax::JavaScript),
            (&["a.ts"], Syntax::TypeScript),
            (&["a.jsx", "a.tsx"], Syntax::Tsx),
            (&["a.css"], Syntax::Css),
            (&["a.sh", ".bashrc", ".envrc"], Syntax::Bash),
            (&["a.diff", "0001-fix.patch"], Syntax::Diff),
            (&["a.go"], Syntax::Go),
            (&["a.c", "a.h"], Syntax::C),
            (&["Makefile", "GNUmakefile", "rules.mk"], Syntax::Make),
            (
                &[".env", ".env.local", ".env.example", "prod.env"],
                Syntax::Env,
            ),
            (
                &[
                    "Dockerfile",
                    "Dockerfile.dev",
                    "api.dockerfile",
                    "Containerfile",
                ],
                Syntax::Dockerfile,
            ),
            (&["tox.ini", "setup.cfg"], Syntax::Ini(Continued::Indented)),
            (
                &[".gitconfig", "backup.service", "neuedit.desktop"],
                Syntax::Ini(Continued::Backslash),
            ),
            (&["a.md"], Syntax::Markdown),
            (&["a.html"], Syntax::Html),
        ] {
            for name in names {
                assert_eq!(of(name), Some(syntax), "{name}");
            }
        }
    }

    #[test]
    fn a_name_that_tells_no_format_gets_no_colors() {
        for name in [
            "nginx.conf",
            "haproxy.cfg",
            "notes.txt",
            "app.log",
            "table.csv",
            "LICENSE",
            "query.sql",
            ".environment",
            "py",
        ] {
            assert_eq!(of(name), None, "{name}");
        }
    }

    #[test]
    fn the_extension_goes_before_the_start_of_the_name() {
        assert_eq!(of(".env.ts"), Some(Syntax::TypeScript));
        assert_eq!(of("Dockerfile.md"), Some(Syntax::Markdown));
    }

    #[test]
    fn only_syntaxes_without_a_grammar_are_read_here() {
        assert!(Syntax::Env.parts("A=1").is_some());
        assert!(Syntax::Toml.parts("a = 1").is_none());
    }

    #[test]
    fn lines_know_where_they_start() {
        let text = "a\r\n\n日本\nend";
        let found: Vec<_> = lines(text).collect();
        assert_eq!(found, [(0, "a"), (3, ""), (4, "日本"), (11, "end")]);
    }

    /// Whatever the text, the spans are in order, apart, and between characters.
    #[test]
    fn odd_text_is_read_without_harm() {
        let pieces = [
            "KEY=",
            "\"",
            "'",
            "`",
            "\\",
            "\n",
            "\r\n",
            "#",
            " ",
            "\t",
            "日本",
            "[",
            "]",
            ":",
            "=",
            "${",
            "$",
            "}",
            "RUN ",
            "FROM ",
            "<<EOF",
            "EOF",
            "--",
            "export ",
            "a",
            "# escape=`\n",
            "HEALTHCHECK ",
            "ONBUILD ",
        ];
        // A fixed sequence, so that a failure can be repeated.
        let mut state = 0x2545_f491_4f6c_dd1d_u64;
        let mut next = |below: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state % below as u64) as usize
        };
        for _ in 0..4000 {
            let text: String = (0..next(24)).map(|_| pieces[next(pieces.len())]).collect();
            for syntax in [
                Syntax::Env,
                Syntax::Dockerfile,
                Syntax::Ini(Continued::Indented),
                Syntax::Ini(Continued::Backslash),
            ] {
                told(&text, syntax.parts(&text).unwrap());
            }
        }
    }
}
