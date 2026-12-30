# Changelog

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions
follow [Semantic Versioning](https://semver.org/). [RELEASING.md](RELEASING.md) says what
that means before 1.0.

## Unreleased

## 0.5.0 - 2026-12-30

- **Changed:** follow the light or dark appearance of the desktop by default. Neu Edit was light until now unless `config.toml` said otherwise; `theme = "light"` keeps it so. `"light"` and `"dark"` work as before, and so does `Ctrl+Shift+T`, which switches until Neu Edit ends
- Create a file with `Ctrl+N` (`⌘N` on macOS), the menu or the button of an empty window. It is a tab named 「無題」 until it is saved; the name offered then is its first heading. `new_file = "text"` in the settings makes plain text instead of Markdown
- Save under another name with `Ctrl+Shift+S` (`⇧⌘S`). A new file made this way takes the permissions of the one it came from into account, and is not executable; a file that is replaced keeps its own. A file open in another tab is not written over
- Add a settings tab, opened with `Ctrl+,` (`⌘,` on macOS) or from the menu. Changes take effect at once in every window and are written to `config.toml`, where comments and the order of the lines are kept. Changes made to the file by hand are followed too
- Add `font_size` for the text of Markdown and source, from 12 to 24
- Look for a new version from the settings, or once a day if that is switched on; it is off by default. The menu then offers it, marked with a dot on Linux, and Neu Edit shows how to update for the way it was installed. It does not update itself, and tells GitHub neither its version nor anything about the system
- In a narrow window, show the × of a tab that is not selected only while the pointer is on it, so that more of the names can be read
- Fixed saving over a file with an access control list (ACL) or another group than usual: its permissions and ACL are kept. If the system does not let Neu Edit keep them, it says so and leaves the file as it is
- Ask before saving through a symbolic link that has come to lead to another file, even one with the same contents, and never save over a file open in another tab that way
- Fixed saving files whose names are longer than about 230 bytes
- Updated zbus to 5.19.2 and 6.10.0, and zvariant to 5.15.2, on Linux ([RUSTSEC-2026-0740](https://rustsec.org/advisories/RUSTSEC-2026-0740), [RUSTSEC-2026-0741](https://rustsec.org/advisories/RUSTSEC-2026-0741)). macOS is not affected

## 0.4.0 - 2026-12-29

- Open PNG, JPEG, WebP and GIF images in tabs. Zoom with `Ctrl` (`⌘` on macOS) and the mouse wheel, `+` or `-`; `0` fits the image to the window and `1` shows it at its actual size. The same controls appear over the image when the mouse moves. Neu Edit never modifies these files
- Play animated GIF and WebP images. If an animation is too large, only the first frame is shown, and the status line says so
- View and edit SVG files. `Ctrl+E` (`⌘E` on macOS) switches between the image and its source, and the image includes unsaved changes. If the source has an error, the last valid image stays and the status line shows the line number. Scripts in an SVG do not run, and external files are not loaded
- Reload images when their files change, including images embedded in Markdown. An image that cannot be shown is replaced by the reason
- Release the memory used by images when their document is closed, and unload images that are out of view when all of them together exceed 256 MB
- Reduced memory retained on Linux after repeatedly opening and closing large Markdown files
- Offer Neu Edit for images and SVGs under "Open With" in Finder and Linux file managers
- Fixed Neu Edit becoming the default app on macOS for some files without being chosen, such as TOML and INI, and on some Macs Markdown, JSON and YAML. Finder may no longer offer it for some of these files, depending on the version of macOS and the other apps installed
- Offer Neu Edit for Ubuntu in a signed apt repository, so that updates come with those of the system. [README.md](README.md#ubuntu) has the steps
- Add an application menu on Linux with every command, its shortcut and the version. `F10` opens it, except while an input method is composing text
- Add `Ctrl+Q` on Linux to quit after asking about unsaved changes in every window
- Recognize more language names in Markdown code blocks for syntax highlighting: `Python` and `JSON` as well as `python` and `json`, and `shell`, `zsh`, `jsx`, `jsonl`, `python3`, `golang` and `patch`
- Complete the fix for [RUSTSEC-2026-0724](https://rustsec.org/advisories/RUSTSEC-2026-0724) on Linux by updating zbus 5, which accessibility and other parts use, to 5.19.1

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
