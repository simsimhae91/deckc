#!/bin/sh
# Installs the deckc binary from GitHub Releases (macOS and Linux, x86_64 and arm64). No Rust needed.
#
#   curl -fsSL https://raw.githubusercontent.com/simsimhae91/deckc/main/install.sh | sh
#
# DECKC_VERSION=v0.1.0   install that release instead of the latest
# DECKC_INSTALL_DIR=dir  install into dir instead of ~/.local/bin
# DECKC_DOWNLOAD_BASE=url  download deckc-<target>.tar.gz(.sha256) from url (a mirror)
set -eu

repo=simsimhae91/deckc
version=${DECKC_VERSION:-latest}
dir=${DECKC_INSTALL_DIR:-$HOME/.local/bin}

fail() { echo "deckc install: $*" >&2; exit 1; }

case $(uname -s) in
    Darwin) os=apple-darwin ;;
    Linux) os=unknown-linux-musl ;;
    *) fail "no prebuilt binary for $(uname -s); on Windows download the .zip from https://github.com/$repo/releases" ;;
esac
case $(uname -m) in
    x86_64 | amd64) arch=x86_64 ;;
    arm64 | aarch64) arch=aarch64 ;;
    *) fail "no prebuilt binary for $(uname -m)" ;;
esac
# a shell under Rosetta reports x86_64 on Apple silicon
if [ "$os" = apple-darwin ] && [ "$(sysctl -n hw.optional.arm64 2>/dev/null || true)" = 1 ]; then
    arch=aarch64
fi
target=$arch-$os
if [ "$version" = latest ]; then
    base=https://github.com/$repo/releases/latest/download
else
    base=https://github.com/$repo/releases/download/$version
fi
base=${DECKC_DOWNLOAD_BASE:-$base}

if command -v curl >/dev/null; then
    get() { curl -fsSL --retry 3 -o "$2" "$1"; }
elif command -v wget >/dev/null; then
    get() { wget -q -O "$2" "$1"; }
else
    fail "needs curl or wget"
fi
if command -v sha256sum >/dev/null; then
    sha256() { sha256sum "$1" | cut -d' ' -f1; }
elif command -v shasum >/dev/null; then
    sha256() { shasum -a 256 "$1" | cut -d' ' -f1; }
else
    fail "needs sha256sum or shasum"
fi

tmp=$(mktemp -d "${TMPDIR:-/tmp}/deckc-install.XXXXXX")
trap 'rm -rf "$tmp"' EXIT INT TERM
archive=deckc-$target.tar.gz
echo "downloading $base/$archive"
get "$base/$archive" "$tmp/$archive" || fail "download failed: $base/$archive"
get "$base/$archive.sha256" "$tmp/$archive.sha256" || fail "download failed: $base/$archive.sha256"
want=$(cut -d' ' -f1 < "$tmp/$archive.sha256")
got=$(sha256 "$tmp/$archive")
[ "$want" = "$got" ] || fail "SHA-256 mismatch for $archive: expected $want, got $got"

tar -xzf "$tmp/$archive" -C "$tmp"
mkdir -p "$dir"
cp "$tmp/deckc-$target/deckc" "$dir/deckc.new"
chmod 755 "$dir/deckc.new"
mv -f "$dir/deckc.new" "$dir/deckc"
echo "installed $("$dir/deckc" --version) to $dir/deckc"

case ":$PATH:" in
    *":$dir:"*) ;;
    *) echo "note: $dir is not on your PATH; add it, e.g. export PATH=\"$dir:\$PATH\"" ;;
esac
