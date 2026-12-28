# Packaging

| What | Where |
|---|---|
| The entry in the list of applications | `linux/io.github.Trippy3.neuedit.desktop` |
| Its icon as PNG files, drawn from `../brand/icon.svg` | `linux/icons/` |
| License texts that some crates leave out of what they publish, from their repositories | `licenses/` |
| What macOS is told about the app, and its icon | `macos/Info.plist`, `macos/neuedit.icns` |
| Draws that icon from `macos/icon.svg`, the mark of `../brand/icon.svg` on Apple's grid | `macos/icns.py` |
| The same with a DEV badge, for the copy that is tried beside it ([docs/macos.md](../docs/macos.md)) | `macos/icon-dev.svg`, `macos/neuedit-dev.icns` |
| Makes `Neu Edit.app`, on macOS | `../tools/package-app.py` |
| Starts that app, hands it files and ends it, the way Finder and the Dock do | `../tools/app_check.py` |
| Makes the disk image that people install it from, on macOS, and an archive of the sources that some licenses ask for | `../tools/package-dmg.sh` |
| What the window of that image shows, and what draws it | `macos/dmg.svg`, `macos/dmg.py` |
| Checks what is in the image, and uses the app from it | `../tools/try-dmg.sh` |
| Makes the `.deb` | `../tools/package-deb.sh` |
| Installs or updates, starts and removes it on a clean Ubuntu | `../tools/try-deb.sh` |
| Does both on GitHub, and drafts releases | `../.github/workflows/release.yml`, [RELEASING.md](../RELEASING.md) |

The entry names `text/plain` and `text/html`, not `text/markdown`. Ubuntu names no default
application for Markdown, so an entry that did would become it. Neu Edit is still offered
for Markdown files, as they count as plain text. It starts Neu Edit with `--foreground`: there
is no terminal to give back, and the desktop keeps the messages in its journal.

## macOS

`Neu Edit.app` holds one program, `Contents/MacOS/neuedit`: Finder starts it, and so can a
terminal. Nothing puts it on the `PATH`; whoever wants that makes a link,
as [README.md](../README.md) says.

`Info.plist` offers Neu Edit for text in general and for pictures, and names no single kind of
text: macOS prefers the app that names a kind most exactly, also as an alternative
(`LSHandlerRank`). It declares no type for Markdown and settings files either, as macOS would
then forget which app someone chose for them. Finder therefore offers Neu Edit for such a file
only where macOS knows it as text. `tools/default_apps.py` checks both on a Mac.

The app is signed ad hoc, which macOS on Apple silicon needs to run it at all. That does not
say who made it. The disk image is not signed. Its background is drawn on Linux and kept as
`dmg.png` and `dmg@2x.png`; Finder places the icons when the image is made.
