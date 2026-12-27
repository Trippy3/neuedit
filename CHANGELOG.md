# Changelog

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions
follow [Semantic Versioning](https://semver.org/). [RELEASING.md](RELEASING.md) says what
that means before 1.0.

## Unreleased

- On macOS, `Cmd+Q` quits. It asks about the unsaved edits of every window first; if one of them is to stay, nothing closes
- On macOS, `tools/package-app.py` makes `Neu Edit.app` of a build. Finder starts it and hands it files, and it shares its windows with `neuedit` in a terminal. A window that gets a file comes to the front
- On macOS, Neu Edit has a menu bar. Ending it from the Dock, or logging out, asks about unsaved edits as `Cmd+Q` does; if it could not ask, it would not start
- On macOS, Neu Edit stays when its last window closes, as apps do there. Its icon in the Dock opens a new one. With `--foreground` it still ends
- On macOS, the clause that the input method is converting stands out from the rest of the sentence
- On macOS, text still being composed is not lost when a tab, a window or Neu Edit is closed: it becomes part of the document, which is then asked about

## 0.2.0 - 2026-12-26

- Colors in the source of code and settings files, by their names: Rust, Python, JavaScript, TypeScript, JSX and TSX, Go, C, shell, CSS, JSON and JSONC, TOML, YAML, INI, `.env`, Dockerfile, Makefile, and diffs. Files whose format the name does not tell, such as `.conf`, stay plain, and so do those over 2 MB (256 KB for `.env`, INI and Dockerfile); the status line says so
- The colors of Solarized Light for code are darker, and comments can be read as easily as the text. Comments are upright in both themes, and keys have a color of their own

## 0.1.0 - 2026-12-26

The first version.

- Markdown as rendered, set for Japanese text: tables, code with highlighting and a copy button, Mermaid diagrams and local images
- HTML as rendered, with its own styles and scripts, and without access to the network
- `Ctrl+E` switches between the rendered view and the source, and stays at what you were reading
- Tabs and windows. A tab can be moved to a window of its own, and `neuedit` run again adds tabs to the open window
- `neuedit` ends once the files are open, and tells by its exit code whether all of them are. `--foreground` keeps it in the terminal
- A window without a file, and `Ctrl+O` to choose files
- `Ctrl+B` shows the files of the folder beside the document
- Files changed by other programs reload. Unsaved edits are kept, and nothing is overwritten without asking
- Japanese input on X11 and XWayland, with IBus and fcitx5
- Solarized Light and Dark
- A Debian package for Ubuntu 22.04 and 24.04, amd64
