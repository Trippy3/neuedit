# Packaging

| What | Where |
|---|---|
| The entry in the list of applications | `linux/io.github.Trippy3.neuedit.desktop` |
| Its icon as PNG files, drawn from `../brand/icon.svg` | `linux/icons/` |
| License texts that some crates leave out of what they publish, from their repositories | `licenses/` |
| Makes the `.deb` | `../tools/package-deb.sh` |
| Installs or updates, starts and removes it on a clean Ubuntu | `../tools/try-deb.sh` |
| Does both on GitHub, and drafts releases | `../.github/workflows/release.yml`, [RELEASING.md](../RELEASING.md) |

The entry names `text/plain` and `text/html`, not `text/markdown`. Ubuntu names no default
application for Markdown, so an entry that did would become it. Neu Edit is still offered
for Markdown files, as they count as plain text. It starts Neu Edit with `--foreground`: there
is no terminal to give back, and the desktop keeps the messages in its journal.
