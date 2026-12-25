# Releasing

Packages are made for releases, not for every change. The tag of a version makes GitHub
Actions build the package, try it and put it in a draft. A person tries the draft and
publishes it. Packages built anywhere else are not given out.

## Versions

Versions follow [Semantic Versioning](https://semver.org/). It leaves open what 0.y.z
means, so this is Neu Edit's own rule:

| Before 1.0 | Goes up for |
|---|---|
| z in 0.y.z | Fixes only |
| y in 0.y.z | Anything new or different. What breaks something comes first in the changelog |

What counts as breaking: the command's arguments and exit codes, the names and meaning of
the settings in `config.toml`, how files are read and saved, and the systems the package is
tested on (Ubuntu 22.04 and 24.04, amd64). 1.0.0 is for when these can be kept.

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
5. Install the package from the draft and use it: start it from the list of applications, open files, type Japanese, save. Write down in the pull request what was tried, and on which system.

If something is wrong, fix it and go on with `rc.2`. Tags are not moved or used again.
Publish a candidate only for others to try.

### 2. The version itself

1. Open a pull request that sets the version to `0.2.0` and turns **Unreleased** into `## 0.2.0 - 2027-01-31`, with a new, empty **Unreleased** above it. It changes nothing else: other changes need another candidate.
2. Merge it, wait for CI and tag the commit, as before. It is another commit than the candidate's, since the version is in it. The workflow also updates the package before this one to it.
3. Install the package from the draft over the candidate, start it, open and save a file.
4. Add a few lines in Japanese at the top of the draft's text, and publish it.

Once published, neither files nor tags are replaced. What is wrong is fixed in the next
version.

## What the workflow makes sure of

- The tag is `vX.Y.Z` or `vX.Y.Z-rc.N`, fits the version in `Cargo.toml`, and the changelog has something for it.
- The tagged commit is on `main`, and CI passed for that very commit.
- The package is built once. The files that were tried on Ubuntu 22.04 and 24.04 are the ones in the draft, by their checksums.
- It updates the package of the version before, where there is one.
- Only a tag makes a draft, and only if it has no release yet. Pull requests and runs started by hand cannot.

The workflow of a tag is the one in the tagged commit, so these checks do not stop someone
who may push tags. The repository's settings do: only maintainers may create, move or
delete `v*` tags, and published releases are immutable.

## If the workflow fails

Before there is a draft, run its failed jobs again, or fix the cause and take the next
candidate. If the draft is incomplete, delete the draft, not the tag, and run the failed job
again. The package of a candidate is kept with its run for 90 days; the next version needs
it to try the update.
