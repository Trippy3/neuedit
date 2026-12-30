<h1>
  <img src="docs/images/logo-readme.svg" width="228" height="68" alt="Neu Edit">
</h1>

[日本語](README.ja.md)

Open, read and lightly edit the files an AI agent leaves behind.

Coding agents produce Markdown notes, HTML reports and config files. Neu Edit opens them
from the terminal, shows them rendered, and lets you fix a line and go back to work. It
does not try to replace your code editor.

```bash
neuedit report.html notes.md .env
```

<img src="docs/images/overview-en.gif" width="1080" alt="From the terminal, Neu Edit opens a Markdown report, an HTML dashboard, a screenshot and an SVG diagram that an agent made. The report and the screenshot say 5 attempts, the diagram says 3. Ctrl+E opens the source of the diagram, the 3 is changed to 5, and Ctrl+E shows the updated diagram.">

- **Reads well.** Markdown with tables, code highlighting and a copy button, Mermaid diagrams and local images; HTML with its own styles and scripts. The source of code and settings files, from Python and Rust to TOML and `.env`, has colors too.
- **Pictures too.** PNG, JPEG, WebP, GIF and SVG open in tabs of the same window, and can be zoomed. The source of an SVG can be edited, with the result a key away.
- **One key to the source.** `Ctrl+E` switches between the rendered view and the source, and scrolls to what you were reading, so there is less to search for.
- **Made for Japanese.** Text layout and input were built and tested with Japanese, using IBus and fcitx5 with Mozc.
- **Restricted HTML.** A page's JavaScript runs, but requests to the network are blocked, and it can load only files used for display, such as images and styles, from its own folder and below. External links you click open in your default browser.
- **Follows the agent.** A file changed on disk reloads by itself. If you have unsaved edits, they stay, and you are asked before anything is overwritten.

<img src="docs/images/agent-en.gif" width="1080" alt="In Claude Code, a report is opened in Neu Edit with an exclamation mark and the command. Claude Code is asked to change a number, and the open window shows the new one.">

<img src="docs/images/markdown-en.png" width="1080" alt="A Markdown document in the light theme, with a Mermaid diagram, a table and code. The files of its folder are listed at the left.">

<img src="docs/images/html-en.png" width="1080" alt="A report in HTML with figures and a bar chart, in the dark theme.">

> **Status:** early development. Anything may change before 1.0.
> The user interface is in Japanese only.

## Platforms

- **Linux** on X11, or on Wayland through XWayland. Developed on Ubuntu 22.04 with GNOME.
- **macOS** 15 or later, on Macs with Apple silicon.

## Install

### Ubuntu

For Ubuntu 22.04 and 24.04 on amd64.

#### With apt

```bash
sudo wget -qO /etc/apt/keyrings/neuedit.gpg https://github.com/Trippy3/neuedit/raw/main/packaging/linux/neuedit-archive-keyring.gpg
echo "deb [arch=amd64 signed-by=/etc/apt/keyrings/neuedit.gpg] https://github.com/Trippy3/neuedit/releases latest/download/" | sudo tee /etc/apt/sources.list.d/neuedit.list
sudo apt update && sudo apt install neuedit
```

New versions come with your usual `sudo apt update` and `sudo apt upgrade`. If you have
installed a `.deb` before, this updates it.

To remove Neu Edit and the repository:

```bash
sudo apt remove neuedit
sudo rm /etc/apt/sources.list.d/neuedit.list /etc/apt/keyrings/neuedit.gpg
```

#### From a file

Each [release](https://github.com/Trippy3/neuedit/releases) has a `.deb`, and the commands to check and install it. To update, install the newer one the same way.

#### If you have built it yourself

`~/.cargo/bin/neuedit` is usually found first. `cargo uninstall neuedit` removes that one.

### macOS

#### With Homebrew

```bash
brew install trippy3/tap/neuedit
```

[Homebrew](https://brew.sh) installs the app and the `neuedit` command.

| To | Run |
|---|---|
| Update | `brew upgrade --cask neuedit` |
| Remove | `brew uninstall --cask neuedit` |

Quit Neu Edit before either. While it runs, they stop, and the app stays as it was. If
Homebrew then says that the cask is not trusted, run `brew trust --cask trippy3/tap/neuedit`.

The first start has to be [allowed](#allowing-it-to-start). macOS may ask for that again
after an update.

Homebrew can take over a Neu Edit that you installed from the disk image, if it is the same
version as the one Homebrew offers. Just after a release, that may still be the version
before. Quit Neu Edit, then run:

```bash
brew install --cask --adopt trippy3/tap/neuedit
```

If you once made a link to `neuedit` yourself, that one may be found first. `which -a neuedit`
shows them all; delete the link if you do not need it.

#### From the disk image

Download `NeuEdit-<version>-macos-arm64.dmg` from
[Releases](https://github.com/Trippy3/neuedit/releases), open it, and drag Neu Edit to
Applications.

#### Allowing it to start

Neu Edit is not notarized by Apple, so macOS warns you the first time. To allow it:

1. Open Neu Edit in Applications. At the warning, click Done, not Move to Trash.
2. In System Settings, open Privacy & Security, scroll down, and click Open Anyway.
3. The warning comes back. Click Open Anyway or Open.

Before you open the disk image, the [GitHub CLI](https://cli.github.com) can tell whether GitHub Actions
built the file:

```bash
gh attestation verify NeuEdit-<version>-macos-arm64.dmg --repo Trippy3/neuedit
```

#### The command, updates and removal, after the disk image

To use `neuedit` in a terminal too, make a link. Finder and the Dock do not need it.

```bash
sudo mkdir -p /usr/local/bin
sudo ln -s "/Applications/Neu Edit.app/Contents/MacOS/neuedit" /usr/local/bin/neuedit
```

To update, quit Neu Edit and drag the new one over it in the same way. The link and your
settings stay as they are. macOS may ask you to allow Neu Edit again after an update. If it
does, do the same as the first time.

To remove it, move Neu Edit from Applications to the Trash, and delete
`/usr/local/bin/neuedit` if you made the link. Settings are in `~/.config/neuedit`,
and when it last looked for a new version in `~/.local/state/neuedit`.

#### Opening files from Finder

Depending on the version of macOS and the other apps installed, "Open With" in Finder may not
list Neu Edit for Markdown and some settings files. Open them with `⌘O` in Neu Edit or from
a terminal.

## Build

You need [Rust](https://rustup.rs) (the right version is installed by itself). On macOS, add
only the Command Line Tools (`xcode-select --install`). On Ubuntu 22.04 or 24.04:

```bash
sudo apt install build-essential pkg-config \
  libfontconfig-dev libwebkit2gtk-4.1-dev \
  libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev
```

Then:

```bash
git clone https://github.com/Trippy3/neuedit
cd neuedit
cargo install --path crates/neuedit --locked
```

The command is `neuedit`. For something shorter, add an alias to your shell:

```bash
alias ne=neuedit
```

## Use

```text
neuedit [--light | --dark] [--foreground] [--] [FILE...]
```

Files open as tabs in one window. Starting `neuedit` again adds tabs to the window that is
already open. Without a file it opens an empty window, to choose files from or start a new
one. The files in the same folder can be shown beside the document; those Neu Edit cannot
open are grey.

`neuedit` ends as soon as the files are open, so the terminal, or the agent working in it,
can go on. Closing the terminal leaves Neu Edit and unsaved edits as they are. The exit code
is 0 if all the files are open, 1 if Neu Edit could not start or could not read one of them,
and 2 if the command line is wrong. To look into a problem, `--foreground` keeps Neu Edit in
the terminal, with its messages, if none is running yet; the exit code then comes when its
windows are closed.

An agent whose sandbox ends everything a command has started ends Neu Edit too, once the
command is done.

On macOS, use `⌘` in place of `Ctrl`, except for `Ctrl+Tab`.

| Key | Action |
|---|---|
| `Ctrl+N` | New file |
| `Ctrl+O` | Choose files to open |
| `Ctrl+B` | Show or hide the sidebar, with the files of the folder |
| `Ctrl+E` | Switch between the rendered view and the source |
| `Ctrl+S` | Save; a new file asks where |
| `Ctrl+Shift+S` | Save under another name |
| `Ctrl+W` | Close the tab |
| `Ctrl+Tab`, `Ctrl+Shift+Tab` | Next, previous tab (also `Ctrl+PageDown`, `Ctrl+PageUp`) |
| `Ctrl+Shift+N` | Move the tab to a window of its own (or drag it out) |
| `Ctrl+Shift+T` | Switch between Solarized Light and Dark until Neu Edit ends |
| `Ctrl+,` | Open the settings |
| `Ctrl++`, `Ctrl+-` | Zoom in, out (pictures) |
| `Ctrl+0`, `Ctrl+1` | Fit a picture to the window, show it at its own size |
| `Ctrl+Q` | Quit, closing every window (asks about unsaved edits first) |
| `F10` | Open the menu (Linux only) |

On macOS, Neu Edit stays when its last window closes; `⌘Q` quits.

`Ctrl+N` opens an untitled tab. You choose its name and place when you first save it; for
Markdown, the first heading is offered as the name.

The rendered views of Markdown and SVG show your unsaved edits. The rendered view of HTML
shows the file as last loaded or saved: press `Ctrl+S` to see your edits.

The settings open in a tab. They are kept in `~/.config/neuedit/config.toml`, which can be
edited by hand too; comments stay:

```toml
theme = "dark"       # "system" (default: as the desktop is), "light" or "dark"
font_size = 18       # of Markdown and source, 12 to 24 (default: 16)
window = "windows"   # "tabs" (default) or "windows": one window per file
new_file = "text"    # what Ctrl+N makes: "markdown" (default) or "text"

[update]
check = false        # true: look for a new version, at most once a day (default: false)
```

The settings also have a button that looks for a new version. If there is one, the menu says
so, and Neu Edit shows how to update the way you installed it; it never updates itself. It
asks GitHub, and sends neither the version you use nor anything about your system or files.
It does not ask by itself until you switch that on.

### Pictures

A picture opens fitted to the window, and a very tall one at its top, as wide as the window.
Move the mouse over it for the buttons that zoom, or turn the wheel with `Ctrl` held. Drag
it, or turn the wheel, to see the parts outside the window.

When the file of a picture changes, it is shown anew, in Markdown too. PNG, JPEG, WebP and
GIF pictures open up to 64 MiB and 64 megapixels, and Neu Edit never writes to them. GIF and
WebP pictures that move are played; of one that is too large for that, only the first frame
is shown.

An SVG opens as a picture too, up to 10 MiB like any other document, and `Ctrl+E` switches to
its source. The zoom and the place are the same when you come back. With a mistake in the source, the picture before stays, and the
status line tells the line. Scripts in an SVG do not run, and no file or web address it names
is loaded.

### Syntax highlighting

The name of a file tells its format, and the source is colored by it. Files of other
formats, such as `.conf`, stay plain.

| Kind | Formats |
|---|---|
| Programs | Rust, Python, JavaScript, TypeScript, JSX, TSX, Go, C, shell |
| Settings and data | JSON, JSONC, TOML, YAML, INI, `.env` |
| Others | Markdown, HTML, SVG, CSS, Dockerfile, Makefile, diff and patch |

Files over 2 MiB (256 KiB for `.env`, INI and Dockerfile) are shown without colors, and are
edited and saved as any other. This limit is not for Markdown, HTML and SVG.

## Limits

- UTF-8 only. Other encodings are refused rather than damaged. Byte order marks and line endings are kept as they were.
- Files over 10 MiB do not open yet, except PNG, JPEG, WebP and GIF pictures, which open up to 64 MiB.
- An SVG that adapts to dark colors is shown in its light ones.
- Images from the web are not loaded in Markdown.
- With fcitx5, a tab moved to a new window starts with Japanese input turned off.
- If the input method answers very late, clicking while composing can enter the text twice.

Planned: opening files by fuzzy search, an outline, and search in the text.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). Report security problems as described in
[SECURITY.md](SECURITY.md).

## License

[Apache-2.0](LICENSE). Neu Edit is built on [GPUI](https://github.com/zed-industries/gpui),
[GPUI Fast](https://github.com/longbridge/gpui-fast) and
[GPUI Kit](https://github.com/longbridge/gpui-kit). Material from other projects in this
repository is listed in [THIRD_PARTY.md](THIRD_PARTY.md).
