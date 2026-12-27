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
are tested on (Ubuntu 22.04 and 24.04 on amd64, macOS 15 and later on Apple silicon). 1.0.0 is for when these can be kept.

Candidates are `0.2.0-rc.1`, `0.2.0-rc.2` and so on. The first release needs one, and so
does any that changes how the package is made or installed. Others may do without.

The version is in one place, `Cargo.toml` at the top. Only the pull request that prepares a
release changes it.

## The changelog

A pull request that changes something for users adds a line under **Unreleased** in
[CHANGELOG.md](CHANGELOG.md). The release says what the changelog says.

## Making a release

### 1. A candidate

1. Open a pull request that sets the version to `0.2.0-rc.1`, in `Cargo.lock` too (`cargo check` does that). Leave the changelog's lines under **Unreleased**: the candidate shows them, and the version itself needs them later.
2. Run all of `tools/smoke-parallel.sh` and `tools/ime/run.sh`. The Release workflow makes and tries the package by itself, as `Cargo.toml` has changed.
3. Merge it, note the commit it became on `main`, and wait until CI has passed there.
4. Tag that commit, by its hash: `git tag v0.2.0-rc.1 HASH && git push origin v0.2.0-rc.1`
5. Install the package from the draft and use it: start it from the list of applications, open files, type Japanese, save. On a Mac do the same with the disk image, downloaded with a browser, so that macOS asks as it will ask others. Write down in the pull request what was tried, and on which system.

If something is wrong, fix it and go on with `rc.2`. Tags are not moved or used again.
Publish a candidate only for others to try.

### 2. The version itself

1. Look at everything that changed since the candidate that was tried, not only at this pull request: `git fetch origin && git diff v0.2.0-rc.1 origin/main`. If other pull requests were merged in between, make another candidate.
2. Open a pull request that sets the version to `0.2.0` and turns **Unreleased** into `## 0.2.0 - 2027-01-31`, with a new, empty **Unreleased** above it. It changes nothing else.
3. Merge it and wait for CI. Look once more, `git diff --stat v0.2.0-rc.1 HASH`: only `Cargo.toml`, `Cargo.lock` and `CHANGELOG.md` may be there. Tag the commit, as before. It is another commit than the candidate's, since the version is in it.
4. Install the package from the draft over the candidate, start it, open and save a file. The same with the disk image on a Mac.
5. Add a few lines in Japanese at the top of the draft's text, and publish it.

Once published, neither files nor tags are replaced. What is wrong is fixed in the next
version.

## What the workflow makes sure of

- The tag is `vX.Y.Z` or `vX.Y.Z-rc.N`, fits the version in `Cargo.toml`, and the changelog has something for it.
- The tagged commit is on `main`, and CI passed for that very commit.
- The package is built once. The files that were tried on Ubuntu 22.04 and 24.04 are the ones in the draft, by their checksums.
- The disk image is built once, too. The one tried on macOS 15 and 26 is the one in the draft. What it holds, its ad hoc signature and how the app starts, saves and ends are checked there; the warning of macOS about a downloaded app is not.
- A pull request leaves that disk image to download, once it was tried. It is what a release would hold, except for the version.
- One `SHA256SUMS` lists all files, and GitHub attests where they come from.
- The package installs on a clean system, and in another one it updates an older package: the newest candidate of the same version. A candidate, and a version that had none, updates the last version published.
- If that older package cannot be had, or is not the right one by its name, version and checksum, the workflow stops. The update is left out only while no version has been published yet, for a candidate or a version without one.
- Only a tag makes a draft, and only if it has no release yet. Pull requests and runs started by hand cannot.

The workflow of a tag is the one in the tagged commit, so these checks do not stop someone
who may push tags. The repository's settings do: only maintainers may create, move or
delete `v*` tags, and published releases are immutable.

## If the workflow fails

Before there is a draft, run its failed jobs again, or fix the cause and take the next
candidate. If the draft is incomplete, delete the draft, not the tag, and run the failed job
again. The package of a candidate is kept with its run for 90 days, and its version cannot
be made without it: after that, make another candidate.
