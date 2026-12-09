#!/bin/zsh
# PowerPoint comparison (spec/tests.md 6).
#
#   tools/ppt-check.sh          build the showcase and ppt-text decks, export each .pptx to PDF with
#                               Microsoft PowerPoint.app, render 144 dpi PNGs and word boxes with Poppler,
#                               and measure deckc's previews against them -> tools/out/compare.md
#   tools/ppt-check.sh --lo     the same with LibreOffice in place of PowerPoint (a dry run of the
#                               measuring tool only; it is not the comparison the spec asks for)
#   tools/ppt-check.sh --measure  measure again on the PowerPoint export already in tools/out (no
#                               build, no export; for changes to the measuring tool)
#
# PowerPoint is driven with AppleScript the same way as the spike's ppt-export.sh: the file goes through
# PowerPoint's container folder so it opens without a file-access prompt. Run it from a terminal (the
# script needs to control PowerPoint.app).
set -euo pipefail
ROOT=${0:A:h:h}
OUT=$ROOT/tools/out
RENDERER=ppt
MEASURE_ONLY=0
case ${1:-} in
  --lo) RENDERER=lo ;;
  --measure) MEASURE_ONLY=1 ;;
  "") ;;
  *) echo "usage: tools/ppt-check.sh [--lo | --measure]" >&2; exit 2 ;;
esac

cd "$ROOT"
cargo build --release --quiet
(cd tools/compare && cargo build --release --quiet)
DECKC=$ROOT/target/release/deckc
COMPARE=$ROOT/tools/compare/target/release/deckc-compare

if (( MEASURE_ONLY )); then
  [[ -f $OUT/showcase-ppt.xhtml && -f $OUT/ppt-text-ppt.xhtml ]] || { echo "no PowerPoint export in $OUT: run tools/ppt-check.sh first" >&2; exit 1; }
else
rm -rf "$OUT"
mkdir -p "$OUT/work/fonts"
for f in Pretendard-Regular.otf Pretendard-Bold.otf NotoSansKR-Regular.ttf NotoSansKR-Bold.ttf; do
  [[ -f $HOME/Library/Fonts/$f ]] || { echo "missing font: $HOME/Library/Fonts/$f" >&2; exit 1; }
  ln -s "$HOME/Library/Fonts/$f" "$OUT/work/fonts/$f"
done
cp -R tests/assets "$OUT/work/assets"
fi

export_pdf() {  # $1 = .pptx, $2 = .pdf
  if [[ $RENDERER == lo ]]; then
    soffice --headless -env:UserInstallation=file://$OUT/lo-profile --convert-to pdf --outdir "${2:h}" "$1" >/dev/null
    mv "${1:r}.pdf" "$2" 2>/dev/null || mv "${2:h}/${1:t:r}.pdf" "$2"
    return
  fi
  local C=~/Library/Containers/com.microsoft.Powerpoint/Data/deckc-check
  mkdir -p "$C"
  cp "$1" "$C/in.pptx"
  rm -f "$C/out.pdf"
  osascript - "$C/in.pptx" "$C/out.pdf" <<'OSA'
on run argv
  set inFile to POSIX file (item 1 of argv)
  set outFile to (POSIX file (item 2 of argv)) as text
  tell application "Microsoft PowerPoint"
    activate
    open inFile
    delay 3
    set pres to active presentation
    save pres in outFile as save as PDF
    close pres saving no
  end tell
end run
OSA
  cp "$C/out.pdf" "$2"
}

result=0
R=tools/out  # paths in the reports are relative to the project folder
for name in showcase ppt-text; do
  if (( ! MEASURE_ONLY )); then
    cp "tests/fixtures/$name.json" "$OUT/work/$name.json"
    ( cd "$OUT/work" && "$DECKC" build "$name.json" --out "$OUT/$name.pptx" >/dev/null && "$DECKC" preview "$name.json" --out-dir "$OUT/$name-deckc" >/dev/null )
    export_pdf "$OUT/$name.pptx" "$OUT/$name-$RENDERER.pdf"
    mkdir -p "$OUT/$name-$RENDERER"
    pdftoppm -r 144 -png "$OUT/$name-$RENDERER.pdf" "$OUT/$name-$RENDERER/p"
    pdftotext -bbox-layout "$OUT/$name-$RENDERER.pdf" "$OUT/$name-$RENDERER.xhtml"
  fi
  "$COMPARE" "$R/work/$name.json" "$R/$name-deckc" "$R/$name-$RENDERER" "$R/$name-$RENDERER.xhtml" "$R" "$name" || result=1
done

{
  echo "# deckc 프리뷰와 ${RENDERER/ppt/PowerPoint} 비교"
  echo
  echo "$(date '+%Y-%m-%d %H:%M') · deckc $("$DECKC" --version | cut -d' ' -f2) · 덱 showcase, ppt-text · 조건은 명세 tests.md 6절"
  [[ $RENDERER == lo ]] && echo && echo "**LibreOffice 로 돌린 시험 실행이다. 명세의 비교(PowerPoint)가 아니다.**"
  for name in showcase ppt-text; do echo; sed 's/^#/##/' "$OUT/$name.md"; done
} > "$OUT/compare.md"
echo "$OUT/compare.md"
exit $result
