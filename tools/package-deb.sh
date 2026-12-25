#!/bin/bash
# Make a Debian package of the release build, in target/deb:
#
#     tools/package-deb.sh [REVISION]
#
# Build it on the oldest Ubuntu it is to run on: it needs at least the libraries it was
# built with. Beside the package go the sources its licenses ask to offer, and SHA256SUMS.
# Needs dpkg-dev, and what building Neu Edit needs.
set -euo pipefail
cd "$(dirname "$0")/.."
revision=${1:-1}
[[ $revision =~ ^[0-9A-Za-z.+~]+$ ]] || { echo "not a revision: $revision" >&2; exit 2; }
id=io.github.Trippy3.neuedit

python3 -I tools/check_vendor.py
# The compilers write the paths of the sources into the binary: without the ones of whoever
# builds it. Of several that match, the last counts.
cargo_home=${CARGO_HOME:-$HOME/.cargo}
flags=() c_flags=
for map in "$HOME=/home" "$cargo_home=/cargo" "$(rustc --print sysroot)=/rust" "$PWD=/neuedit"; do
    [[ $map != *[[:space:]]* ]] || { echo "a path with a space: $map" >&2; exit 2; }
    flags+=("--remap-path-prefix=$map") c_flags+=" -ffile-prefix-map=$map"
done
CARGO_ENCODED_RUSTFLAGS=$(IFS=$'\x1f'; echo "${flags[*]}") \
    CFLAGS="${CFLAGS:-}$c_flags" CXXFLAGS="${CXXFLAGS:-}$c_flags" \
    cargo build --release --locked -p neuedit
version=$(target/release/neuedit --version | cut -d' ' -f2)
version=$(python3 -I tools/release.py deb-version "$version")-$revision
arch=$(dpkg --print-architecture)
rm -rf target/deb
out=target/deb
root=$out/root doc=$out/root/usr/share/doc/neuedit
umask 022
mkdir -p "$root/DEBIAN" "$doc"
install -D -m 755 target/release/neuedit "$root/usr/bin/neuedit"
install -D -m 644 packaging/linux/$id.desktop "$root/usr/share/applications/$id.desktop"
icons=$root/usr/share/icons/hicolor
install -D -m 644 brand/icon.svg "$icons/scalable/apps/$id.svg"
for size in 16 24 32 48 64 96 128 256 512; do
    install -D -m 644 "packaging/linux/icons/neuedit-$size.png" "$icons/${size}x$size/apps/$id.png"
done
gzip -9n < CHANGELOG.md > "$doc/changelog.gz"
python3 -I tools/licenses.py "$out/licenses" --sources "$out/sources"
# All in this one file: small installations of Ubuntu drop every other one in the folder.
{
    echo "Neu Edit, https://github.com/Trippy3/neuedit"
    sed -n 2p NOTICE
    echo
    echo "Licensed under the Apache License, Version 2.0, which follows. After it: the notices,"
    echo "the material from others in Neu Edit's own source, and what it is built with."
    for part in LICENSE NOTICE THIRD_PARTY.md brand/Sora-OFL.txt "$out/licenses"; do
        printf '\n%s\n\n' "$(printf '=%.0s' {1..80})"
        cat "$part"
    done
} > "$doc/copyright"

# dpkg-shlibdeps wants a source package around it.
mkdir -p "$out/shlibs/debian"
printf 'Source: neuedit\n\nPackage: neuedit\nArchitecture: any\n' > "$out/shlibs/debian/control"
binary=$PWD/$root/usr/bin/neuedit
depends=$(cd "$out/shlibs" && dpkg-shlibdeps -O "$binary" | sed -n 's/^shlibs:Depends=//p')
[ -n "$depends" ] || { echo "dpkg-shlibdeps found no libraries" >&2; exit 1; }

# Recommended: loaded while running, not linked. apt installs them too.
cat > "$root/DEBIAN/control" <<END
Package: neuedit
Version: $version
Architecture: $arch
Maintainer: The Neu Edit Authors <4991409+Trippy3@users.noreply.github.com>
Section: editors
Priority: optional
Homepage: https://github.com/Trippy3/neuedit
Installed-Size: $(du -sk --apparent-size "$root/usr" | cut -f1)
Depends: $depends
Recommends: libegl1, libgl1-mesa-dri, libvulkan1, mesa-vulkan-drivers, xdg-desktop-portal, xdg-utils, fonts-noto-cjk
Description: read and lightly edit the files an AI agent leaves behind
 Neu Edit opens Markdown, HTML and plain text files quickly, shows them rendered or as
 their source, and saves small changes. Its user interface is in Japanese.
END
(cd "$root" && find usr -type f -print0 | sort -z | xargs -0 md5sum > DEBIAN/md5sums)

# Whatever still names a home folder stops here, as does what names this folder.
if grep -raoE '/(home|Users)/[[:alnum:]._-]+/[[:graph:]]{0,80}' "$root" > "$out/paths" ||
    grep -raoF -e "$HOME/" -e "$PWD/" -e "$cargo_home/" "$root" >> "$out/paths"; then
    echo "the package names folders of whoever builds it:" >&2
    sort "$out/paths" | uniq -c | sort -rn | head -20 >&2
    exit 1
fi
rm "$out/paths"

# No ~ in the files' names: GitHub changes special characters in them, and SHA256SUMS
# would name other files.
name=neuedit_${version//\~/.}
deb=${name}_$arch.deb
dpkg-deb --root-owner-group -Zxz -z6 --build "$root" "$out/$deb" > /dev/null
tar -C "$out/sources" --sort=name --owner=0 --group=0 -cf "$out/${name}_sources.tar" .
(cd "$out" && sha256sum neuedit_* > SHA256SUMS)
rm -rf target/deb/root target/deb/shlibs target/deb/sources target/deb/licenses
ls -l "$out"
