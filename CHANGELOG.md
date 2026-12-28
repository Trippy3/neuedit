# Changelog

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions
follow [Semantic Versioning](https://semver.org/). [RELEASING.md](RELEASING.md) says what
that means before 1.0.

## Unreleased

- PNG, JPEG, WebP and GIF pictures open in tabs. They can be zoomed with `Ctrl` (`⌘` on macOS) and the wheel, `+`, `-`, `0` to fit the window and `1` for their own size, and are shown anew when their file changes. Buttons over the picture do the same with the mouse, and go when the pointer rests. Animated GIF and WebP pictures play; of one too large for that, the first frame is shown, and the status line says so. Neu Edit never writes to pictures
- SVG files open as the picture, drawn as a browser draws them, and zoom like the other pictures. `Ctrl+E` (`⌘E` on macOS) switches to their source. The picture shows what is in the editor, saved or not. With a mistake in the source, the picture before stays, and the status line tells the line. Scripts in an SVG do not run, and no file or address it names is loaded
- Neu Edit is offered for pictures and SVGs by the file manager on Linux and by Finder, without becoming their default
- Pictures in Markdown are shown anew when their files change, and once a missing or broken one is mended. Why one is not shown stands in its place, and in the status line. Closing a document frees the memory of its pictures. Those out of sight are freed, too, once all open pictures take more than 256 MB; it is no limit for the whole app
- Fixed Neu Edit becoming the default app on macOS for some files, such as TOML and INI, and on some Macs Markdown, JSON and YAML. Unless you chose Neu Edit for them, they open in another app again after the update, and Finder still offers Neu Edit
- Reduced memory retained on Linux after repeatedly opening and closing large Markdown files
- On Linux, a menu at the right end of the tab bar has every command, with its shortcut, and tells the version. `F10` opens it, unless an input method is converting text
- On Linux, `Ctrl+Q` quits, after asking about the unsaved edits of every window. If one of them is to stay, nothing closes
- Code blocks in Markdown have colors by more names of their language, in the view and in the source: `Python` and `JSON` as well as `python` and `json`, and `shell`, `zsh`, `jsx`, `jsonl`, `python3`, `golang` and `patch`
- On Linux, the other version of the D-Bus library, which accessibility and other parts use, is updated to one with the fix for [RUSTSEC-2026-0724](https://rustsec.org/advisories/RUSTSEC-2026-0724), too

## 0.3.2 - 2026-12-28

- Improved the safety of displaying local images and SVGs in Markdown
- Added size and rendering limits for images in Markdown, including animated GIF and WebP
- Limited individual local files loaded by HTML pages to 256 MB
- On Linux, text copied in Neu Edit can be pasted into web browsers

## 0.3.1 - 2026-12-28

- On Linux, a message from another program on the message bus (D-Bus) could stop the dialog for choosing files until Neu Edit was started again ([RUSTSEC-2026-0724](https://rustsec.org/advisories/RUSTSEC-2026-0724)). The library is updated there. An older version of it, which other parts such as accessibility use, has no fix yet. macOS is not affected

## 0.3.0 - 2026-12-27

- Neu Edit runs on macOS 15 and later, on Macs with Apple silicon. It comes as a disk image, not notarized by Apple: [README.md](README.md) says how to allow it the first time
- On macOS, Finder and the Dock open files in the same windows as `neuedit` in a terminal, and a window that gets a file comes to the front. Neu Edit is offered for text files without becoming their default
- On macOS, quitting with `⌘Q`, from the Dock or by logging out asks about the unsaved edits of every window first. If one of them is to stay, nothing closes. If it could not ask, Neu Edit would not start
- On macOS, Neu Edit stays when its last window closes, as apps do there. With `--foreground` it still ends
- On macOS, the clause that the input method is converting has a color and a thick line. Text still being composed is not lost when something is closed: it becomes part of the document, which is then asked about
- The button for the files of the folder calls them the sidebar, as the menu bar of macOS does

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
