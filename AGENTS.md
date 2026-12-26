# Working on Neu Edit

For coding agents of any kind. What is here is what the code does not say, and what past
changes got wrong. How to build, test and open a pull request is in
[CONTRIBUTING.md](CONTRIBUTING.md), and why Neu Edit is as it is in
[docs/design.md](docs/design.md) (Japanese). Read both before your first change.

## What Neu Edit is

A reader with lightweight editing, for the Markdown, HTML and settings files that coding
agents leave behind. When in doubt, choose what serves these, in this order:

1. A file opens so fast that starting Neu Edit is not noticed.
2. It is comfortable to read, Japanese text above all, and an HTML page looks as its author meant.
3. A small correction can be made without losing the place.

Keep the reading area free of controls that are not needed. Language servers, completion
and managing files are out of scope. Propose a large change in an issue first.

## Keep changes focused

- Do one thing. Leave out unrelated refactoring, dependency updates and formatting.
- Rules that need no window belong in `crates/ne-core`, which does not depend on GPUI, with unit tests.
- Both builds must work: the default one on GPUI Fast, and `--no-default-features` on the official GPUI.
- Code, comments and commits are in English. The user interface and `docs/` are in Japanese.

## Promises to the user

- **Files keep their form.** The BOM, line endings and the end of the file are saved as they were read. What is not valid UTF-8 is refused, not repaired.
- **What others wrote is not lost.** Never overwrite changes by other programs without confirmation, and check for them again right before saving. Never discard unsaved edits silently.
- **Input goes where it was typed.** Keep its order across IME composition, clicks, focus changes, tab switches and window moves. Input that arrives late must never change another document.
- **A page stays in its folder and off the network.** Do not loosen what `serve` and `bridge` in `ne-core` allow, nor the page's Content Security Policy, to make a page look right.

## Traps

- On X11 a click overtakes the keys typed before it, as those go through the input method. When the app itself switches a tab or moves the focus, for example for a file from another `neuedit`, go through `input_order::after_input`. [docs/ime.md](docs/ime.md) says why.
- Names of files, targets of links and arguments can hold control characters. Before they reach a terminal or a log, put them through `told::line`. `told::lines` is only for messages whose line breaks are intended.
- Tell why a file could not be read or saved with `disk::why`. The system's own words change their language with the environment.
- Whoever runs `neuedit` may read its output to the end. The process that stays must not keep any file of the caller open, whatever its number.
- An HTML page is a window of its own above everything GPUI draws. What has to be seen over it needs room beside it.
- Read [vendor/README.md](vendor/README.md) before touching `vendor/`, and run `python3 tools/check_vendor.py` after. Cargo only warns when the patch is no longer used.

## Tests

- For a fix, add a regression test and see it fail without the fix, where practical. Never weaken an existing check to make it pass.
- Drive the real sequence of keys, clicks and file changes, not the function that was fixed.
- Leave the user's desktop alone: use `tools/smoke-parallel.sh` and `tools/ime/run.sh`, which run on hidden displays. `tools/smoke.py` run directly takes the keyboard. Do not change the settings of IBus, fcitx5 or Mozc.
- Run one heavy job at a time. A busy machine makes the tests of timing fail.
- Say exactly what was run, on which commit, and what was not. A known problem seen again is reported as one, not as a pass.

## Leave to the maintainer

- The version in `Cargo.toml`, tags and releases, unless asked for ([RELEASING.md](RELEASING.md)). Users' changes only get a line under **Unreleased** in the changelog.
- Posting to other projects. Prepare what should go upstream, and say so.

This repository is public. Keep personal paths, addresses, keys and real `.env` files out of
code, tests, logs, pictures and pull requests.
