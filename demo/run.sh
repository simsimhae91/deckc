#!/usr/bin/env bash
# deckc demo: lint, build and preview the 7-slide showcase deck, then show what happens to a deck
# that overflows on purpose. Runs from a fresh clone: the Pretendard fonts are in demo/fonts.
#
#   demo/run.sh        # → demo/out/showcase.pptx, demo/out/png/slide-1.png … slide-7.png
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

OUT=demo/out
rm -rf "$OUT"
mkdir -p "$OUT"
# the decks name fonts/… and assets/… relative to their own folder
cp tests/fixtures/showcase.json tests/fixtures/overflow-ko-en.json "$OUT/"
ln -s ../fonts "$OUT/fonts"
ln -s ../../tests/assets "$OUT/assets"

cargo build --release --quiet
deckc=target/release/deckc
step() { printf '\n\033[1m== %s\033[0m\n' "$*"; }

step "1. lint the showcase deck: no errors"
"$deckc" lint "$OUT/showcase.json"

step "2. build a native, editable .pptx"
"$deckc" build "$OUT/showcase.json" --out "$OUT/showcase.pptx"

step "3. preview: one PNG per slide, drawn from the same layout"
"$deckc" preview "$OUT/showcase.json" --out-dir "$OUT/png"
ls "$OUT/png"

step "4. lint a deck that overflows on purpose: element ids and exact coordinates"
code=0; "$deckc" lint "$OUT/overflow-ko-en.json" || code=$?
echo "exit code $code"

step "5. build refuses it: no .pptx is written"
code=0; "$deckc" build "$OUT/overflow-ko-en.json" --out "$OUT/overflow.pptx" >/dev/null 2>&1 || code=$?
echo "exit code $code; $OUT/overflow.pptx exists: $([[ -e $OUT/overflow.pptx ]] && echo yes || echo no)"

step "done"
echo "open $OUT/showcase.pptx     # open it in PowerPoint or Keynote"
echo "open $OUT/png               # the previews"
