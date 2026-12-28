#!/usr/bin/env python3
"""Try installing and updating with apt, in containers, from a stand-in for GitHub:

    python3 -I tools/try_apt.py [IMAGE...]      ubuntu:22.04 and ubuntu:24.04 by default

Packages with nothing in them, a key that is thrown away and a server on this computer alone.
Nothing here is changed or installed. Needs docker, gpg and dpkg-dev.
"""

import http.server
import os
import subprocess
import sys
import tempfile
import threading
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))
import apt_index  # noqa: E402
from test_apt_index import make_deb, make_key  # noqa: E402

LATEST = "/releases/latest/download/"
# As the README has them, except for the address.
SOURCE = """Types: deb
URIs: http://127.0.0.1:{port}/releases/
Suites: latest/download/
Architectures: amd64
Signed-By: /usr/share/keyrings/neuedit-archive-keyring.gpg
"""
PINS = """Package: *
Pin: release o=Neu Edit
Pin-Priority: -1

Package: neuedit
Pin: release o=Neu Edit
Pin-Priority: 500
"""
# Runs in the container. What is newest is what /try/latest says, for the server too.
STEPS = r"""
set -u
wrong=0
is() { if [ "$2" = "$3" ]; then echo "PASS  $1"; else echo "FAIL  $1: '$2', not '$3'"; wrong=1; fi; }
has() { dpkg-query -W -f '${Version}' "$1" 2>/dev/null; }
newest() { echo "$1" > /try/latest; }
# Fails for a warning, too: apt goes on with the old index then.
update() { apt-get update -o APT::Update::Error-Mode=any > /tmp/said 2>&1; }
rm -rf /etc/apt/sources.list /etc/apt/sources.list.d/*
cp /try/neuedit.sources /etc/apt/sources.list.d/
cp /try/neuedit.pins /etc/apt/preferences.d/neuedit
cp /try/one.gpg /usr/share/keyrings/neuedit-archive-keyring.gpg

newest v0.3.0; update; is "the index is taken" $? 0
[ "$wrong" = 0 ] || cat /tmp/said
apt-get install -y neuedit > /tmp/said 2>&1; is "it is installed" "$(has neuedit)" 0.3.0-1
newest v0.3.1; update; is "a new version is seen" $? 0
newest v0.3.2
apt-get upgrade -y > /tmp/said 2>&1; is "the index before still leads to its version" "$(has neuedit)" 0.3.1-1
update; apt-get upgrade -y > /tmp/said 2>&1; is "it is updated" "$(has neuedit)" 0.3.2-1
newest changed; update; is "a changed index is refused" "$([ $? != 0 ] && echo yes)" yes
newest foreign; update; is "one with another signature is refused" "$([ $? != 0 ] && echo yes)" yes
newest none; update; is "a version without an index is told" "$([ $? != 0 ] && echo yes)" yes
is "and what is installed stays" "$(has neuedit)" 0.3.2-1
newest more; update; is "an index with more in it" $? 0
apt-get install -y sudo-extra > /tmp/said 2>&1; is "gives nothing but Neu Edit" "$(has sudo-extra)" ""
newest v0.3.1; update; apt-get upgrade -y > /tmp/said 2>&1; is "an older index takes nothing back" "$(has neuedit)" 0.3.2-1
apt-get remove -y neuedit > /tmp/said 2>&1
rm /etc/apt/sources.list.d/neuedit.sources /etc/apt/preferences.d/neuedit /usr/share/keyrings/neuedit-archive-keyring.gpg
is "it is removed" "$(has neuedit)" ""
exit $wrong
"""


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
    changed.write_bytes(changed.read_bytes().replace(b"Suite: stable", b"Suite: stabil"))
    release("foreign", "0.3.3", "home2", other)
    (folder / "releases/none").mkdir()
    more = release("more", "0.3.2")
    extra = make_deb(folder, "9.0", name="sudo-extra").rename(more / "extra.deb")
    index = (more / "Packages").read_bytes() + (
        f"\n{apt_index.fields(extra).strip()}\nFilename: download/more/extra.deb\nSize: {extra.stat().st_size}\n"
        f"SHA256: {apt_index.hashlib.sha256(extra.read_bytes()).hexdigest()}\n").encode()
    (more / "Packages").write_bytes(index)
    with mock.patch.dict(os.environ, GNUPGHOME=str(folder / "home")):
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
            (shared / "neuedit.sources").write_text(SOURCE.format(port=port))
            (shared / "neuedit.pins").write_text(PINS)
            (shared / "one.gpg").write_bytes((folder / "one.gpg").read_bytes())
            print(f"== {image}", flush=True)
            done = subprocess.run(["docker", "run", "--rm", "--network", "host", "--memory", "1g",
                                   "--volume", f"{shared}:/try", image, "bash", "-c", STEPS])
            if done.returncode:
                failed.append(image)
        sys.exit(f"failed: {', '.join(failed)}" if failed else 0)


if __name__ == "__main__":
    main(sys.argv[1:] or ["ubuntu:22.04", "ubuntu:24.04"])
