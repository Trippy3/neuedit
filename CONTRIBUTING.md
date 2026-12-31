# Contributing

Issues and pull requests are welcome in English or Japanese（日本語でどうぞ）. Neu Edit is
maintained by one person in their spare time, so an answer may take a while.

**Please open an issue before a large change.** Neu Edit is for reading files and editing
them lightly; language servers, completion and the like are out of scope.
[docs/design.md](docs/design.md) (Japanese) says what has been decided and why.

## Making a change

1. Branch from `main`.
2. Add a test for what you fix or add. What does not need a window belongs in `ne-core`, where it is easy to test.
3. Run what CI runs:

   ```bash
   cargo fmt --all --check
   cargo clippy --workspace --all-targets --locked -- -D warnings
   cargo clippy --workspace --all-targets --no-default-features --locked -- -D warnings
   cargo test --workspace --locked
   cargo build -p neuedit --no-default-features --locked
   python3 tools/check_vendor.py
   python3 -I tools/test_release.py
   python3 -I tools/test_apt_index.py
   python3 -I tools/test_ci_jobs.py
   python3 -I tools/test_ci_again.py
   python3 -I tools/test_ci_earlier.py
   python3 -I tools/test_codemagic.py
   python3 -I tools/test_default_apps.py
   python3 -I tools/licenses.py target/licenses
   tools/ime/unit.sh
   cargo deny check    # cargo install cargo-deny
   ```

4. If users will notice the change, add a line to [CHANGELOG.md](CHANGELOG.md) under **Unreleased**. Leave the version as it is ([RELEASING.md](RELEASING.md)).
5. Open a pull request. Say what you changed, why, and how you tried it. GitHub has few Macs: a draft waits for none, and `tools/ci_jobs.py` tells which changes need one. A new file that no Mac has to see gets a rule there. A job that GitHub gave up because no Mac was free is run again by itself, up to five times.

### When GitHub has no Mac

A maintainer can have Codemagic run the same checks as well (`codemagic.yaml`), by a push of the
commit of the pull request to the branch `codemagic/NUMBER`. The branch is deleted afterwards.
Look at the changes first: they run there. The result appears in the pull request as `macOS on
Codemagic`. It does not replace GitHub's, and GitHub does not hold a merge back for either, so
whoever merges looks at both, for the newest commit:

| GitHub | Codemagic | Merge |
|---|---|---|
| passed | not run | yes |
| no Mac was free | passed | yes |
| passed | a check failed | no |
| a check failed | passed | no |
| no Mac was free | not run | no |

That no Mac was free is not a failure: GitHub cancelled the job before it had a machine. A check
that failed is looked into, and not run elsewhere until it passes.

Code, comments and commit messages are in English; the user interface and the documents in
`docs/` are in Japanese. Commit subjects start with a type: `feat:`, `fix:`, `refactor:`,
`docs:`, `test:`, `perf:`, `ci:` or `chore:`.

## Updating dependencies

Dependabot opens the pull requests ([.github/dependabot.yml](.github/dependabot.yml)), and a person merges them. An ordinary
update waits 7 days after its release, a new major version of a crate 14. A security update does not wait.

Look at these in every one of them, a security update too:

- The crates that are new in `Cargo.lock`, also those that others bring in: who publishes them, and what for
- Build scripts and procedural macros that are new or changed. They run while Neu Edit is built
- For an action, that it is still pinned to a commit
- For `gpui*`, [vendor/README.md](vendor/README.md): the vendored crate has to fit the version

An advisory without a fix can be ignored in `deny.toml`, with the reason, a date on which the exception ends, and what has to
happen for it to be removed. `patched = "deny"` stays, so that a version with a fix cannot go back.

## Tests that need a screen

These are not run in CI. Build with `cargo build --release` first, and see that it ended well: a build that fails leaves the binary of the one before. The smoke and input method tests refuse one with other libraries than `Cargo.lock`, but cannot tell an old Neu Edit with the same ones. To test another version on purpose, set `NE_ANY_BINARY=1`. Choose by what changed:

| What changed | What to run |
|---|---|
| Colors, spacing, text sizes | A look at the screen, in Light and Dark |
| Prompts, the order of their buttons | `tools/prompts/run.sh`, `tools/ime/run.sh n-ask.b` |
| Tabs, focus, moving tabs | `tools/ime/run.sh detach gap.b nofocus.b` |
| Saving, changes by other programs | The groups of `smoke-parallel.sh` for it |
| Japanese input, `vendor/` | All of `tools/ime/run.sh` |
| Any change to the app, once before its pull request is merged | All of `smoke-parallel.sh` |
| The Linux package, dependencies | `tools/package-deb.sh`, then `tools/try-deb.sh` in a container, or the Release workflow, started by hand, for both ([packaging/README.md](packaging/README.md)) |

| Command | What it checks |
|---|---|
| `tools/smoke-parallel.sh WORKDIR [GROUP...]` | Opening, saving, tabs, prompts, HTML, in about a minute. Works in new folders inside `WORKDIR`, on hidden displays. Needs `xvfb`, `python3-gi` and `fluxbox` (or another window manager, named in `NE_TEST_WM`) |
| `python3 -I tools/smoke.py WORKDIR [GROUP...]` | The same, one after another on your own display. Takes the keyboard for about 5 minutes |
| `tools/ime/run.sh` | Japanese input, in a private X server ([tools/ime/README.md](tools/ime/README.md)) |
| `python3 -I tools/try_apt.py [IMAGE...]` | Installing and updating with apt, in containers. Needs `docker` |
| `tools/prompts/run.sh` | Prompts opened again and again under OpenGL |
| `tools/try-macos.sh [FILE...]` | On a Mac: builds the app and opens it, beside a real one ([docs/macos.md](docs/macos.md)) |
| `tools/default_apps.py` | On a Mac: whether files still open with the app they did, and Finder offers this one, too |
| `tools/try-files.sh` | On a Mac: the same with pictures and SVGs, offered by Finder, and what to look at |

## The vendored crate

`vendor/gpui-fast-linux` is a published crate with our changes to Japanese input. Read
[vendor/README.md](vendor/README.md) before touching it, and offer fixes upstream where you can.

## AI tools

Neu Edit is developed with the help of AI coding tools, and you may use them too. You are
responsible for what you submit: read it, understand it and try it before opening a pull
request. [AGENTS.md](AGENTS.md) is what they should know about this repository.

## License

Contributions are accepted under the [Apache License 2.0](LICENSE), as its section 5 says.
There is no contributor agreement to sign.
