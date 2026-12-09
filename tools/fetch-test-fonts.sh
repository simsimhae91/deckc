#!/bin/sh
# Puts the four test fonts in one folder for `DECKC_TEST_FONTS` (CI, Linux): Pretendard from this
# repository's fonts/, Noto Sans KR 400 and 700 downloaded from Google Fonts (v40) and checked by
# SHA-256.
#
#   tools/fetch-test-fonts.sh test-fonts && DECKC_TEST_FONTS=$PWD/test-fonts cargo test
set -eu
dir=${1:?usage: tools/fetch-test-fonts.sh <folder>}
root=$(cd "$(dirname "$0")/.." && pwd)
mkdir -p "$dir"
cp "$root/fonts/Pretendard-Regular.otf" "$root/fonts/Pretendard-Bold.otf" "$dir/"

sha256() { if command -v sha256sum >/dev/null; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -d' ' -f1; }
fetch() { # file url sha256
    if [ ! -f "$dir/$1" ] || [ "$(sha256 "$dir/$1")" != "$3" ]; then
        curl -fsSL --retry 3 -o "$dir/$1" "$2"
    fi
    got=$(sha256 "$dir/$1")
    if [ "$got" != "$3" ]; then
        echo "error: $1 has SHA-256 $got, expected $3" >&2
        exit 1
    fi
}
fetch NotoSansKR-Regular.ttf https://fonts.gstatic.com/s/notosanskr/v40/PbyxFmXiEBPT4ITbgNA5Cgms3VYcOA-vvnIzzuoyeLQ.ttf 84e2b8acadd0a01af9f0de6b0a2d29117fb5b0eabd7c2f8353d9d2da0461d5fa
fetch NotoSansKR-Bold.ttf https://fonts.gstatic.com/s/notosanskr/v40/PbyxFmXiEBPT4ITbgNA5Cgms3VYcOA-vvnIzzg01eLQ.ttf 7c81aeacbc15d1a18de6928dddf66cf272fa1dcc401715cfd8325def9390533f
echo "test fonts in $dir"
