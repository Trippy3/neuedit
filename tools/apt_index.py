"""The index that lets apt install Neu Edit from its releases on GitHub.

The newest release is the repository. Beside the package it holds two files: `Packages`, which
describes that one package, and `InRelease`, the signed hash of `Packages`. They are published
with the package in one moment. `Packages` names the package by the address of its version, so
that whoever still has an older index gets the older package.
"""

import hashlib
import re
import subprocess
import tempfile
from email.utils import formatdate
from pathlib import Path

# Users have both names from the first index on: apt refuses one that changes them, until the user agrees.
ORIGIN = "Neu Edit"
SUITE = "latest/download"  # As in the address in the README. With another one, apt warns at every update.
# The public half of the key, as users have it. The other half is with the maintainer alone.
KEY = Path(__file__).resolve().parent.parent / "packaging/linux/neuedit-archive-keyring.gpg"
FILES = ("InRelease", "Packages")


def fields(deb, *names):
    return subprocess.run(["dpkg-deb", "--field", deb, *names], check=True, stdout=subprocess.PIPE, text=True).stdout


def packages(deb, version):
    """What `Packages` says: the package's own description, and where it is."""
    # ~ sorts a candidate before its version, but candidates are not in the repository.
    wanted = f"Package: neuedit\nVersion: {version}-1\nArchitecture: amd64\n"
    if (found := fields(deb, "Package", "Version", "Architecture")) != wanted:
        raise SystemExit(f"{deb.name} is another package:\n{found}")
    data = deb.read_bytes()
    return (f"{fields(deb).strip()}\nFilename: download/v{version}/{deb.name}\nSize: {len(data)}\n"
            f"SHA256: {hashlib.sha256(data).hexdigest()}\n").encode()


def release_file(index, now=None):
    """What is signed. Without an end date: a published release takes no newer one."""
    return (f"Origin: {ORIGIN}\nLabel: {ORIGIN}\nSuite: {SUITE}\nArchitectures: amd64\n"
            f"Date: {formatdate(now, usegmt=True)}\nSHA256:\n"
            f" {hashlib.sha256(index).hexdigest()} {len(index)} Packages\n")


def undated(text):
    return re.sub(r"^Date: .*$", "Date:", text, count=1, flags=re.MULTILINE)


def fingerprint(key):
    if not key.is_file():
        raise SystemExit(f"there is no key yet: {key}")
    shown = subprocess.run(["gpg", "--batch", "--show-keys", "--with-colons", key], check=True,
                           stdout=subprocess.PIPE, text=True).stdout
    return next(line.split(":")[9] for line in shown.splitlines() if line.startswith("fpr:"))


def sign(text, key):
    """`text` with a signature by the key whose public half is `key`. gpg asks for its password."""
    done = subprocess.run(["gpg", "--clearsign", "--digest-algo", "SHA512", "--local-user", fingerprint(key)],
                          input=text.encode(), stdout=subprocess.PIPE)
    if done.returncode:
        raise SystemExit("gpg did not sign the index")
    verified(done.stdout, key)
    return done.stdout


def verified(signed, key):
    """The text in `signed`, if it was signed by `key`: with gpgv, as apt does it."""
    with tempfile.TemporaryDirectory() as folder:
        text = Path(folder, "text")
        done = subprocess.run(["gpgv", "--keyring", key.absolute(), "--output", text], input=signed, capture_output=True)
        if done.returncode or not text.is_file():
            raise SystemExit("the index is not signed by the key that users have")
        return text.read_text(encoding="utf-8")


def write(deb, version, folder, key):
    """Makes and signs both files in `folder`."""
    index = packages(deb, version)
    signed = sign(release_file(index), key)
    paths = [folder / name for name in FILES]
    for path, data in zip(paths, (signed, index)):
        path.write_bytes(data)
    check(folder, deb, version, key)
    return paths


def check(folder, deb, version, key):
    """Fails unless the files in `folder` are signed, and lead to `deb` and to nothing else."""
    signed, index = ((folder / name).read_bytes() for name in FILES)
    # The name counts, too: the rule in the README, for what apt may take from here, goes by it.
    if undated(verified(signed, key)) != undated(release_file(index)):
        raise SystemExit("InRelease has another name than Neu Edit, or is for other files than Packages")
    if index != packages(deb, version):
        raise SystemExit(f"Packages does not describe {deb.name} alone")
