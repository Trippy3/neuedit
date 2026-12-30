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
2. Run all of `tools/smoke-parallel.sh` and `tools/ime/run.sh`, in one go with the build so that nothing old is tested: `cargo build --release --locked && tools/smoke-parallel.sh WORKDIR && tools/ime/run.sh`. The Release workflow makes and tries the package by itself, as the version has changed. Before that, have `main` tried on every version of macOS (step 2 of the version itself).
3. Merge it, note the commit it became on `main`, and wait until CI has passed there.
4. Tag that commit, by its hash: `git tag v0.2.0-rc.1 HASH && git push origin v0.2.0-rc.1`
5. Install the package from the draft and use it: start it from the list of applications, open files, type Japanese, save. On a Mac do the same with the disk image, downloaded with a browser, so that macOS asks as it will ask others. Write down in the pull request what was tried, and on which system.

If something is wrong, fix it and go on with `rc.2`. Tags are not moved or used again.
Publish a candidate only for others to try.

### 2. The version itself

1. Look at everything that changed since what was tried, not only at this pull request: `git fetch origin && git diff v0.2.0-rc.1 origin/main`, or from the commit that the package tried was made of. Try again what the changes could have broken. After a candidate, that means another candidate.
2. Have `main` tried on every version of macOS (the list is in `tools/release.py`) as soon as all that is to be in the version is there: `gh workflow run macos.yml --ref main -f all=true -R Trippy3/neuedit`. Go on with something else; Macs can take long to get. If nothing that matters on a Mac changes after it, the pull request of the next step asks for one Mac, not seven. It finds the run by itself, and accepts it for 14 days. Without such a run, it tries every version itself.
3. Open a pull request that sets the version to `0.2.0` and turns **Unreleased** into `## 0.2.0 - 2027-01-31`, with a new, empty **Unreleased** above it. It changes nothing else. Wait for the macOS workflow and the Release workflow too, which `main` does not ask for. Without a candidate, run all of `tools/smoke-parallel.sh` and `tools/ime/run.sh` first, in one go with the build as above, unless that was done and nothing they test has changed.
4. Merge it and wait for CI. Tag that commit, by its hash: `git tag v0.2.0 HASH && git push origin v0.2.0`. After a candidate, look once more first, `git diff --stat v0.2.0-rc.1 HASH`: only `Cargo.toml`, `Cargo.lock` and `CHANGELOG.md` may be there.
5. Install the package from the draft over the one before, start it, open and save a file. Check the files by `SHA256SUMS` and `gh attestation verify`, and read the draft's text against the README. The disk image needs a Mac again only if something in it has changed that matters there since it was tried.
6. Write an introduction in Japanese and English to a file and put it at the top of the draft's text: `python3 -I tools/release.py introduce v0.2.0 FILE`. The file has the introduction alone. The changelog, folded, and how to install are in the draft already. Sign the index for apt: `python3 -I tools/release.py sign-apt v0.2.0` (below). Then publish it: `python3 -I tools/release.py publish v0.2.0`. Do not edit the draft in another way. GitHub can replace its tag by `untagged-...` then, and would publish it so; these three name the tag with each change, and look at it before and after.

Once published, neither files nor tags are replaced. What is wrong is fixed in the next
version.

### 3. The index for apt

apt installs Neu Edit from the releases themselves: `releases/latest/download/` is the repository, and holds `InRelease` and `Packages` beside the package. They have to be in the draft before it is published, as no file can be added later. apt looks into the newest version alone, so `publish` refuses one without them.

`python3 -I tools/release.py sign-apt v0.2.0` fetches the package from the draft, checks it by `SHA256SUMS` and its attestation, describes it in `Packages`, signs that, and adds both files to the draft. gpg asks for the password of the key. It may be run again until the draft is published. `publish` fetches all of it anew, and publishes only if the key is that of the tagged commit, the package has its checksum and attestation, and the index is signed by that key, has the name `Neu Edit` and leads to this package alone. Both take a `gh` that knows `gh attestation`, which the one of Ubuntu 22.04 and 24.04 may not: unpack a [newer one](https://github.com/cli/cli/releases) anywhere and put its folder first, `PATH=FOLDER/bin:$PATH python3 -I tools/release.py sign-apt v0.2.0`.

Before the first release with it, and when `tools/apt_index.py` changes, run `python3 -I tools/try_apt.py`: installing, updating and what has to be refused, with the commands of the README, in containers and with a key that is thrown away. After publishing, do in a container what the README says, with the real address.

GitHub tells apt which version is the latest one with a delay, and for each file apart. In the first minutes after publishing, `apt update` may get the old index, or a new `InRelease` with an old `Packages`. It fails then, keeps what it had, and works a little later: wait some minutes before trying it. If a version without a good index was published after all, making the one before the latest again (`gh release edit v0.1.0 --latest`) brings the old index back, with the same delay. The files of a published version cannot be changed.

The key signs what runs as root on the computers of users:

- It is for this alone, and has a long password of its own. Its secret half stays with the maintainer, not on GitHub, and never in this repository. The public half is `packaging/linux/neuedit-archive-keyring.gpg`.
- It was made with `gpg --quick-gen-key "Neu Edit Archive Signing Key" ed25519 sign never`. It has no end date: users have a copy of the public half, and would get no updates after that date.
- A copy of the secret half and of the certificate that revokes it are in a password manager, as text, or on an encrypted medium that is not left in the computer. They are written there directly, not to the disk first: `gpg --armor --output MEDIUM/neuedit-key.asc --export-secret-keys FINGERPRINT` and `cp ~/.gnupg/openpgp-revocs.d/FINGERPRINT.rev MEDIUM/`.
- Once a year, see that the copy can be read and used. In a folder that is thrown away: `export GNUPGHOME=$(mktemp -d)`, `gpg --import MEDIUM/neuedit-key.asc`, `echo test | gpg --clearsign | gpg --verify`, then `gpgconf --kill all`, `rm -r "$GNUPGHOME"` and `unset GNUPGHOME`. Look also who may publish releases.
- To change the key while it is safe, first release a version whose package brings the new public half to those who have the old one, signed by the old key.

What if the key is lost, or known to others:

- Revoking it reaches nobody by itself. The computers of users have a copy of the public half, look nowhere for news of it, and go on trusting it.
- Users have to act: remove the old file and add the new key, as the README says. Until then a lost key means no updates for them, and a stolen one that whoever has it can sign packages for them. To be served such packages they would also have to be led to another place than our releases, or our account on GitHub be taken over.
- So: make a new key, change the file, release a version signed by the new one, and say what to do at the top of the README, in the release and in a security advisory. Those who only run `apt update` see an error about the signature, not the reason.

The READMEs keep the steps as short as those of other software: the key, the address, the package. The key is for this repository alone (`signed-by`). That nothing but `neuedit` is offered here is made sure of by `publish`, not by a rule that users would have to add.

### 4. Homebrew

The [tap](https://github.com/Trippy3/homebrew-tap) looks for a new version every 6 hours and opens a pull request for it. To have it at once:

1. `gh workflow run update.yml -R Trippy3/homebrew-tap`
2. In the pull request, only the version and the hash of `Casks/neuedit.rb` may have changed. Click **Approve workflows to run**, wait for `cask-check`, and merge it. It installs the version on one Mac; any other change is tried on macOS 15, 26 and 27.

If the workflow fails, do the same by hand in a clone of the tap: on a new branch, `python3 -I tools/update_cask.py` checks the disk image and writes the version and the hash. Commit that and open a pull request. Until it is merged, Homebrew goes on installing the version before. GitHub turns the schedule off after 60 days without activity: `gh workflow enable update.yml -R Trippy3/homebrew-tap`.

## What the workflow makes sure of

- The tag is `vX.Y.Z` or `vX.Y.Z-rc.N`, fits the version in `Cargo.toml`, and the changelog has something for it.
- The tagged commit is on `main`, and CI passed for that very commit.
- The package is built once. The files that were tried on Ubuntu 22.04 and 24.04 are the ones in the draft, by their checksums.
- The disk image is built once, too. The one tried on macOS 15, 26 and 27 is the one in the draft. What it holds, its ad hoc signature and how the app starts, saves and ends are checked there. It also replaces the last version published, with the settings kept, is offered by Finder without becoming the default for anything, and takes Japanese input. The warning of macOS about a downloaded app is not tried.
- GitHub's Macs with macOS 27.0.1 do not show what WebKit draws, in Safari neither (seen in December 2026). `tools/app_check.py` tells the checks of SVGs as `UNSEEN` there, once `tools/page_probe.py` has found the same without Neu Edit. That is no success: before publishing, open the files of `python3 -I tools/drawings.py FOLDER` with the app from the draft on a real Mac with macOS 27, compare them with what the script says, and write down in the pull request what was seen. What was seen with an earlier build still counts if nothing has changed since that the app is made of, other than its version: `git diff COMMIT vX.Y.Z -- crates vendor packaging Cargo.toml Cargo.lock rust-toolchain.toml tools/package-app.py tools/package-dmg.sh`. Write down that commit, too. On macOS 15 and 26, and as soon as GitHub's macOS 27 shows such pages, an SVG that is not seen is an error.
- A pull request that prepares a release, or changes how the disk image is made, leaves one to download, once it was tried. It is what a release would hold, except for the version.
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
