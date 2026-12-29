# Releasing

Packages are made for releases, not for every change. The tag of a version makes GitHub
Actions build the Linux package and the disk image for macOS, try them and put them in a
draft. A person tries the draft and publishes it. Packages built anywhere else are not given out.

## Versions

Versions follow [Semantic Versioning](https://semver.org/). It leaves open what 0.y.z
means, so this is Neu Edit's own rule:

| Before 1.0 | Goes up for |
|---|---|
| z in 0.y.z | Fixes only |
| y in 0.y.z | Anything new or different. What breaks something comes first in the changelog |

What counts as breaking: the command's arguments and exit codes, the names and meaning of
the settings in `config.toml`, how files are read and saved, and the systems the packages
are tested on (Ubuntu 22.04 and 24.04 on amd64, macOS 15 and later on Apple silicon). 1.0.0
is for when these can be kept.

Candidates are `0.2.0-rc.1`, `0.2.0-rc.2` and so on. Whether a version needs one depends on
how much it changes and what could go wrong. It may do without, also when it changes how a
package is made or installed, if a package made in the same way was installed, updated and
used on a real system: the disk image that a pull request leaves, or what
`tools/package-deb.sh` makes. The pull request says what was tried, on which system, and
what has changed since.

The version is in one place, `Cargo.toml` at the top. Only the pull request that prepares a
release changes it.

## The changelog

A pull request that changes something for users adds a line under **Unreleased** in
[CHANGELOG.md](CHANGELOG.md). The release says what the changelog says.

## Making a release

### 1. A candidate, if there is to be one

1. Open a pull request that sets the version to `0.2.0-rc.1`, in `Cargo.lock` too (`cargo check` does that). Leave the changelog's lines under **Unreleased**: the candidate shows them, and the version itself needs them later.
2. Run all of `tools/smoke-parallel.sh` and `tools/ime/run.sh`. The Release workflow makes and tries the package by itself, as `Cargo.toml` has changed.
3. Merge it, note the commit it became on `main`, and wait until CI has passed there.
4. Tag that commit, by its hash: `git tag v0.2.0-rc.1 HASH && git push origin v0.2.0-rc.1`
5. Install the package from the draft and use it: start it from the list of applications, open files, type Japanese, save. On a Mac do the same with the disk image, downloaded with a browser, so that macOS asks as it will ask others. Write down in the pull request what was tried, and on which system.

If something is wrong, fix it and go on with `rc.2`. Tags are not moved or used again.
Publish a candidate only for others to try.

### 2. The version itself

1. Look at everything that changed since what was tried, not only at this pull request: `git fetch origin && git diff v0.2.0-rc.1 origin/main`, or from the commit that the package tried was made of. Try again what the changes could have broken. After a candidate, that means another candidate.
2. Open a pull request that sets the version to `0.2.0` and turns **Unreleased** into `## 0.2.0 - 2027-01-31`, with a new, empty **Unreleased** above it. It changes nothing else. As the version changes, GitHub tries this pull request on every version of macOS (the list is in `tools/release.py`), and other changes on one: wait for the macOS workflow too, which `main` does not ask for. Without a candidate, run all of `tools/smoke-parallel.sh` and `tools/ime/run.sh` first, unless that was done and nothing they test has changed.
3. Merge it and wait for CI. Tag that commit, by its hash: `git tag v0.2.0 HASH && git push origin v0.2.0`. After a candidate, look once more first, `git diff --stat v0.2.0-rc.1 HASH`: only `Cargo.toml`, `Cargo.lock` and `CHANGELOG.md` may be there.
4. Install the package from the draft over the one before, start it, open and save a file. Check the files by `SHA256SUMS` and `gh attestation verify`, and read the draft's text against the README. The disk image needs a Mac again only if something in it has changed that matters there since it was tried.
5. Write an introduction in Japanese and English to a file and put it at the top of the draft's text: `python3 -I tools/release.py introduce v0.2.0 FILE`. The file has the introduction alone. The changelog, folded, and how to install are in the draft already. Then publish it: `python3 -I tools/release.py publish v0.2.0`. Do not edit the draft in another way. GitHub can replace its tag by `untagged-...` then, and would publish it so; these two name the tag with each change, and look at it before and after.

Once published, neither files nor tags are replaced. What is wrong is fixed in the next
version.

### 3. Homebrew

The [tap](https://github.com/Trippy3/homebrew-tap) looks for a new version every 6 hours and opens a pull request for it. To have it at once:

1. `gh workflow run update.yml -R Trippy3/homebrew-tap`
2. In the pull request, only the version and the hash of `Casks/neuedit.rb` may have changed. Click **Approve workflows to run**, wait for the checks on macOS 15, 26 and 27, and merge it.

If the workflow fails, do the same by hand in a clone of the tap: on a new branch, `python3 -I tools/update_cask.py` checks the disk image and writes the version and the hash. Commit that and open a pull request. Until it is merged, Homebrew goes on installing the version before. GitHub turns the schedule off after 60 days without activity: `gh workflow enable update.yml -R Trippy3/homebrew-tap`.

## What the workflow makes sure of

- The tag is `vX.Y.Z` or `vX.Y.Z-rc.N`, fits the version in `Cargo.toml`, and the changelog has something for it.
- The tagged commit is on `main`, and CI passed for that very commit.
- The package is built once. The files that were tried on Ubuntu 22.04 and 24.04 are the ones in the draft, by their checksums.
- The disk image is built once, too. The one tried on macOS 15, 26 and 27 is the one in the draft. What it holds, its ad hoc signature and how the app starts, saves and ends are checked there; the warning of macOS about a downloaded app is not.
- GitHub's Macs with macOS 27.0.1 do not show what WebKit draws, in Safari neither (seen in December 2026). `tools/app_check.py` tells the checks of SVGs as `UNSEEN` there, once `tools/page_probe.py` has found the same without Neu Edit. That is no success: before publishing, open the files of `python3 -I tools/drawings.py FOLDER` with the app from the draft on a real Mac with macOS 27, compare them with what the script says, and write down in the pull request what was seen. What was seen with an earlier build still counts if nothing has changed since that the app is made of, other than its version: `git diff COMMIT vX.Y.Z -- crates vendor packaging Cargo.toml Cargo.lock rust-toolchain.toml tools/package-app.py tools/package-dmg.sh`. Write down that commit, too. On macOS 15 and 26, and as soon as GitHub's macOS 27 shows such pages, an SVG that is not seen is an error.
- A pull request leaves that disk image to download, once it was tried. It is what a release would hold, except for the version.
- One `SHA256SUMS` lists all files that the workflow makes, and GitHub attests where they come from. `InRelease` and `Packages`, the index for apt, are not among them: they are added to the draft later, and vouched for by the maintainer's signature.
- The package installs on a clean system, and in another one it updates an older package: the newest candidate of the same version. A candidate, and a version that had none, updates the last version published.
- If that older package cannot be had, or is not the right one by its name, version and checksum, the workflow stops. The update is left out only while no version has been published yet, for a candidate or a version without one.
- Only a tag makes a draft, and only if it has no release yet. Pull requests and runs started by hand cannot.

The workflow of a tag is the one in the tagged commit, so these checks do not stop someone
who may push tags. The repository's settings do: only maintainers may create, move or
delete `v*` tags, and published releases are immutable.

## If the workflow fails

Before there is a draft, run its failed jobs again (also those that were cancelled because GitHub had no Mac free), or fix the cause and take the next
candidate or version. If the draft is incomplete, delete the draft, not the tag, and run the failed job
again. The package of a candidate is kept with its run for 90 days, and its version cannot
be made without it: after that, make another candidate.
