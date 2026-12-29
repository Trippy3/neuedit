#!/usr/bin/env python3
"""Try installing and updating with apt, in containers, from a stand-in for GitHub:

    python3 -I tools/try_apt.py [IMAGE...]      ubuntu:22.04 and ubuntu:24.04 by default

What the README says to do, with packages that have nothing in them, a key that is thrown away
and a server on this computer alone.
Nothing here is changed or installed. Needs docker, gpg and dpkg-dev.
"""

import http.server
import os
import re
import subprocess
import sys
import tempfile
import threading
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))
import apt_index  # noqa: E402

LATEST = "/releases/latest/download/"
GITHUB = "https://github.com/Trippy3/neuedit"
TOLD_KEY = re.compile(r"= (FINGERPRINT|[0-9A-F]{40}) \]")  # Where the README compares it.
# Runs in the container. What is newest is what /try/latest says, for the server too.
STEPS = r"""
set -u
wrong=0
is() { if [ "$2" = "$3" ]; then echo "PASS  $1"; else echo "FAIL  $1: '$2', not '$3'"; wrong=1; fi; }
has() { dpkg-query -W -f '${Version}' "$1" 2>/dev/null; }
newest() { echo "$1" > /try/latest; }
# Fails for a warning, too: apt goes on with the old index then.
update() { apt-get update -o APT::Update::Error-Mode=any > /tmp/said 2>&1; }
{ apt-get update && apt-get install -y --no-install-recommends gpg; } > /tmp/said 2>&1 || { cat /tmp/said; exit 1; }
rm -rf /etc/apt/sources.list /etc/apt/sources.list.d/*
# The images have neither of the two. The key is the one that the trial has made.
sudo() { "$@"; }
wget() { [ "$2" = -O ] && [ "${4##*/}" = neuedit-archive-keyring.gpg ] && cp "/try/$served" "$3"; }
key_there() { cmp -s /try/one.gpg /etc/apt/keyrings/neuedit-archive-keyring.gpg && echo yes; }
served=one.gpg; . /try/key > /dev/null; is "the key is added" "$(key_there)" yes
for served in two.gpg none.gpg; do . /try/key > /dev/null 2>&1; done
is "another key, or none, does not take its place" "$(key_there)" yes
. /try/add > /dev/null; is "the repository is added" $? 0

newest v0.3.0; update; is "the index is taken" $? 0
is "without a warning" "$(grep -cE '^(W|E|Warning|Error):' /tmp/said)" 0
[ "$wrong" = 0 ] || cat /tmp/said
apt-get install -y neuedit > /tmp/said 2>&1; is "it is installed" "$(has neuedit)" 0.3.0-1
newest v0.3.1; update; is "a new version is seen" $? 0
newest v0.3.2
apt-get upgrade -y > /tmp/said 2>&1; is "the index before still leads to its version" "$(has neuedit)" 0.3.1-1
update; apt-get upgrade -y > /tmp/said 2>&1; is "it is updated" "$(has neuedit)" 0.3.2-1
newest changed; update; is "a changed index is refused" "$([ $? != 0 ] && echo yes)" yes
newest foreign; update; is "one with another signature is refused" "$([ $? != 0 ] && echo yes)" yes
newest renamed; update; is "one that calls itself Ubuntu is refused" "$([ $? != 0 ] && echo yes)" yes
is "for its name" "$(grep -c "changed its 'Origin' value" /tmp/said)" 1
apt-get install -y sudo-extra > /tmp/said 2>&1; is "and gives nothing else" "$(has sudo-extra)" ""
newest none; update; is "a version without an index is told" "$([ $? != 0 ] && echo yes)" yes
is "and what is installed stays" "$(has neuedit)" 0.3.2-1
newest more; update; is "an index with more in it" $? 0
apt-get install -y sudo-extra > /tmp/said 2>&1; is "gives nothing but Neu Edit" "$(has sudo-extra)" ""
newest v0.3.1; update; apt-get upgrade -y > /tmp/said 2>&1; is "an older index takes nothing back" "$(has neuedit)" 0.3.2-1
apt-get remove -y neuedit > /tmp/said 2>&1
is "it is removed" "$(has neuedit)" ""
. /try/drop; is "the repository is removed" "$(find /etc/apt -name '*neuedit*')" ""
exit $wrong
"""


def gpg(home, *arguments):
    return subprocess.run(["gpg", "--homedir", home, "--batch", "--pinentry-mode", "loopback", "--passphrase", "",
                           *arguments], check=True, capture_output=True).stdout


def make_key(home, name):
    """A new key in `home`; returns a file with its public half."""
    home.mkdir(mode=0o700, exist_ok=True)
    gpg(home, "--quick-gen-key", f"{name} <{name}@example.invalid>", "ed25519", "sign", "never")
    public = home.parent / f"{name}.gpg"
    public.write_bytes(gpg(home, "--export", f"{name}@example.invalid"))
    return public


def make_deb(folder, version, name="neuedit", architecture="amd64"):
    """A package with nothing in it, named as package-deb.sh names it."""
    root = folder / "root"
    (root / "DEBIAN").mkdir(parents=True, exist_ok=True)
    (root / "DEBIAN/control").write_text(f"Package: {name}\nVersion: {version}-1\nArchitecture: {architecture}\n"
                                         "Maintainer: T <t@example.invalid>\nDescription: Trial\n Of nothing.\n")
    deb = folder / f"neuedit_{version}-1_amd64.deb"
    subprocess.run(["dpkg-deb", "--root-owner-group", "--build", root, deb], check=True, capture_output=True)
    return deb


def commands_of(what, readme="README.md"):
    """The one block of commands in the README with `what` in it."""
    text = Path(__file__).resolve().parent.parent.joinpath(readme).read_text(encoding="utf-8")
    block, = (one for one in re.findall(r"^```bash\n(.*?)^```$", text, re.MULTILINE | re.DOTALL) if what in one)
    return block


def make_releases(folder):
    """The folders of the releases, by tag; some are wrong in one way each."""
    key, other = make_key(folder / "home", "one"), make_key(folder / "home2", "two")

    def release(tag, version, home="home", by=key):
        into = folder / "releases" / tag
        into.mkdir(parents=True)
        with mock.patch.dict(os.environ, GNUPGHOME=str(folder / home)):
            apt_index.write(make_deb(into, version), version, into, by)
            return into

    for version in ("0.3.0", "0.3.1", "0.3.2"):
        release(f"v{version}", version)
    changed = release("changed", "0.3.3") / "InRelease"
    changed.write_bytes(changed.read_bytes().replace(b"Label: Neu", b"Label: Now"))
    release("foreign", "0.3.3", "home2", other)
    (folder / "releases/none").mkdir()
    # Signed by the right key, with one more package in it; the second under the name of another repository, too.
    for tag, origin in (("more", apt_index.ORIGIN), ("renamed", "Ubuntu")):
        more = release(tag, "0.3.2")
        extra = make_deb(folder, "9.0", name="sudo-extra").rename(more / "extra.deb")
        index = (more / "Packages").read_bytes() + (
            f"\n{apt_index.fields(extra).strip()}\nFilename: download/{tag}/extra.deb\nSize: {extra.stat().st_size}\n"
            f"SHA256: {apt_index.hashlib.sha256(extra.read_bytes()).hexdigest()}\n").encode()
        (more / "Packages").write_bytes(index)
        with mock.patch.dict(os.environ, GNUPGHOME=str(folder / "home")), mock.patch.object(apt_index, "ORIGIN", origin):
            (more / "InRelease").write_bytes(apt_index.sign(apt_index.release_file(index), key))


def serve(folder, shared):
    """GitHub's addresses: `latest/download/` leads to the newest tag, that to the file."""

    class Releases(http.server.SimpleHTTPRequestHandler):
        def __init__(self, *arguments):
            super().__init__(*arguments, directory=str(folder))

        def do_GET(self):
            # All files here are of the same moment: never "not modified".
            del self.headers["If-Modified-Since"]
            if self.path.startswith(LATEST):
                newest = (shared / "latest").read_text().strip()
                return self.lead(f"/releases/download/{newest}/{self.path.removeprefix(LATEST)}")
            if self.path.startswith("/releases/download/"):
                return self.lead(self.path.replace("/releases/download/", "/files/", 1))
            self.path = self.path.replace("/files/", "/releases/", 1)
            return super().do_GET()

        def lead(self, to):
            self.send_response(302)
            self.send_header("Location", to)
            self.send_header("Content-Length", "0")
            self.end_headers()

        def log_message(self, *_):
            pass

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Releases)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return server.server_address[1]


def main(images):
    with tempfile.TemporaryDirectory(prefix="neuedit-apt-") as name:
        folder = Path(name)
        make_releases(folder)
        failed = []
        for number, image in enumerate(images):
            shared = folder / f"try{number}"
            shared.mkdir()
            port = serve(folder, shared)
            (shared / "latest").write_text("v0.3.0\n")
            (shared / "latest").chmod(0o666)
            for name, what in (("key", "--show-keys"), ("add", "tee /etc/apt"), ("drop", "rm /etc/apt")):
                commands = commands_of(what).replace(f"{GITHUB}/releases/", f"http://127.0.0.1:{port}/releases/")
                (shared / name).write_text(TOLD_KEY.sub(f"= {apt_index.fingerprint(folder / 'one.gpg')} ]", commands))
            for name in ("one.gpg", "two.gpg"):
                (shared / name).write_bytes((folder / name).read_bytes())
            print(f"== {image}", flush=True)
            done = subprocess.run(["docker", "run", "--rm", "--network", "host", "--memory", "1g",
                                   "--volume", f"{shared}:/try", image, "bash", "-c", STEPS])
            if done.returncode:
                failed.append(image)
        sys.exit(f"failed: {', '.join(failed)}" if failed else 0)


if __name__ == "__main__":
    main(sys.argv[1:] or ["ubuntu:22.04", "ubuntu:24.04"])
