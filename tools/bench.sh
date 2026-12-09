#!/bin/zsh
# Benchmark (spec/tests.md 7): deckc vs a LibreOffice + Poppler pipeline on tests/fixtures/bench.json
# (30 slides), on this machine. Writes bench/RESULTS.md; exits 1 when an expected output is missing,
# empty or older than the command that should have written it.
#
#   tools/bench.sh
set -euo pipefail
zmodload zsh/datetime
ROOT=${0:A:h:h}
cd "$ROOT"

RUNS=5
B=bench
DECKC=target/release/deckc
DECK=$B/work/bench.json

fail() { echo "bench: $*" >&2; exit 1; }

# -- inputs: the deck with its fonts and images next to it
python3 -I tools/make-bench.py
rm -rf "$B/work" "$B/in" "$B/out"
mkdir -p "$B/work/fonts" "$B/in"
for f in Pretendard-Regular.otf Pretendard-Bold.otf; do
  [[ -f $HOME/Library/Fonts/$f ]] || fail "missing font $HOME/Library/Fonts/$f"
  ln -s "$HOME/Library/Fonts/$f" "$B/work/fonts/$f"
done
cp -R tests/assets "$B/work/assets"
cp tests/fixtures/bench.json "$DECK"

cargo build --release --quiet

# -- running and checking one command
typeset -A T   # step -> space separated seconds
# check <start> <file>... : every file exists, is not empty and was modified after <start>
check() {
  local start=$1; shift
  local f m
  for f in "$@"; do
    [[ -s $f ]] || fail "missing or empty: $f"
    m=$(stat -f %Fm "$f")
    (( m >= start )) || fail "not written by this run: $f (modified $m, run started $start)"
  done
}
# timed <step> <command...> : wall clock seconds of the command into LAST and T[step]
timed() {
  local step=$1; shift
  local t0=$EPOCHREALTIME
  "$@" >/dev/null 2>&1 || fail "command failed: $*"
  # fixed width: zsh's numeric sort compares the digits after the point as a whole number
  LAST=$(printf '%010.6f' $(( EPOCHREALTIME - t0 )))
  T[$step]+="$LAST "
  START=$t0
}
pngs() { local d=$1 p=$2; local -a l; l=("$d"/$p*.png(N)); (( ${#l} == 30 )) || fail "$d: ${#l} PNG files, expected 30"; print -l $l; }

PROFILE=$(mktemp -d "${TMPDIR:-/tmp}/deckc-bench-lo.XXXXXX")
# LibreOffice finds the deck's fonts (Pretendard in ~/Library/Fonts) through fontconfig; without this
# file it draws with substitutes that have no Hangul (the spike's lo-export.sh does the same)
FC=/opt/homebrew/etc/fonts/fonts.conf
[[ -f $FC ]] || fail "missing $FC (brew install fontconfig)"
export FONTCONFIG_FILE=$FC
LO_ENV="-env:UserInstallation=file://$PROFILE"
LO_ENV_SHOWN="-env:UserInstallation=file://{임시 프로필}"   # the report does not name this machine's folders

deckc_build()   { rm -rf "$B/out/deckc"; mkdir -p "$B/out/deckc"; timed "$1" "$DECKC" build "$DECK" --out "$B/out/deckc/bench.pptx"; check "$START" "$B/out/deckc/bench.pptx"; }
deckc_preview() { rm -rf "$B/out/deckc/png"; timed "$1" "$DECKC" preview "$DECK" --out-dir "$B/out/deckc/png"; check "$START" $(pngs "$B/out/deckc/png" slide-); }
lo_pptx()       { rm -rf "$B/out/lo"; mkdir -p "$B/out/lo"; timed "$1" soffice --headless "$LO_ENV" --convert-to pptx --outdir "$B/out/lo" "$B/in/bench.pptx"; check "$START" "$B/out/lo/bench.pptx"; }
lo_pdf()        { rm -f "$B/out/lo/bench.pdf"; timed "$1" soffice --headless "$LO_ENV" --convert-to pdf --outdir "$B/out/lo" "$B/out/lo/bench.pptx"; check "$START" "$B/out/lo/bench.pdf"; }
lo_png()        { rm -rf "$B/out/lo/png"; mkdir -p "$B/out/lo/png"; timed "$1" pdftoppm -r 144 -png "$B/out/lo/bench.pdf" "$B/out/lo/png/p"; check "$START" $(pngs "$B/out/lo/png" p-); }

# the machine's load (1-minute average) before and after: other programs share the CPU
LOAD0=$(sysctl -n vm.loadavg | awk '{print $2}')
# -- first calls: deckc right after the release build, LibreOffice with a new empty profile
deckc_build first.build; deckc_preview first.preview
# the .pptx LibreOffice reads: the output of that first deckc build, copied (not timed)
cp "$B/out/deckc/bench.pptx" "$B/in/bench.pptx"
lo_pptx first.pptx; lo_pdf first.pdf; lo_png first.png
# -- RUNS timed runs each; LibreOffice keeps the profile of the first call
for i in {1..$RUNS}; do
  deckc_build build; deckc_preview preview
  lo_pptx pptx; lo_pdf pdf; lo_png png
done

# -- numbers
stats() {  # median min max of T[$1], seconds
  local -a v; v=(${(on)${=T[$1]}})
  printf '%.3f %.3f %.3f' ${v[$(( (${#v} + 1) / 2 ))]} ${v[1]} ${v[-1]}
}
row() {  # label step command
  local -a s; s=($(stats $2))
  echo "| $1 | ${s[1]} | ${s[2]} | ${s[3]} | $(printf '%.3f' ${=T[first.$2]}) | \`$3\` |"
}
med() { local -a s; s=($(stats $1)); echo ${s[1]}; }
DECKC_TOTAL=$(( $(med build) + $(med preview) ))
LO_TOTAL=$(( $(med pptx) + $(med pdf) + $(med png) ))
P=$(pngs "$B/out/deckc/png" slide-)
LOAD1=$(sysctl -n vm.loadavg | awk '{print $2}')
LO_FONTS=$(pdffonts "$B/out/lo/bench.pdf" | awk 'NR>2 {sub(/^[A-Z]+\+/, "", $1); print $1}' | sort -u | paste -sd, - | sed 's/,/, /g')
# the same work on both paths: LibreOffice must have drawn with the deck's own font
[[ $LO_FONTS == "Pretendard-Bold, Pretendard-Regular" ]] || fail "LibreOffice drew with $LO_FONTS, not the deck's Pretendard"

{
  echo "# 벤치마크: deckc 와 LibreOffice + Poppler"
  echo
  echo "이 표는 \"같은 일의 서로 다른 구현\" 의 비교가 아니라, 각 도구가 같은 덱을 배치해 \`.pptx\` 파일로 쓰고 슬라이드별 PNG 를 얻는 데 드는 시간의 비교다. LibreOffice 는 deckc 의 JSON IR 을 읽지 못하므로, LibreOffice 경로의 입력은 deckc 의 첫 \`build\` 결과를 복사한 \`bench/in/bench.pptx\`(복사는 시간 재기에 넣지 않음)다."
  echo
  echo "$(date '+%Y-%m-%d %H:%M') · \`tools/bench.sh\` · 덱 \`tests/fixtures/bench.json\`(30장, \`tools/make-bench.py\` 가 쇼케이스 7장을 차례로 되풀이해 만든다)"
  echo
  echo "## 기계와 프로그램"
  echo
  echo "| 항목 | 값 |"
  echo "|---|---|"
  echo "| 칩 | $(sysctl -n machdep.cpu.brand_string) |"
  echo "| 메모리 | $(( $(sysctl -n hw.memsize) / 1073741824 )) GB |"
  echo "| macOS | $(sw_vers -productVersion) ($(sw_vers -buildVersion)) |"
  echo "| deckc | $("$DECKC" --version), release 빌드, 실행 파일 $(stat -f %z "$DECKC" | awk '{printf "%.1f MB", $1/1048576}') |"
  echo "| rustc | $(rustc --version) |"
  echo "| LibreOffice | $(soffice --version | head -1), 앱 크기 $(du -sh /Applications/LibreOffice.app | cut -f1) |"
  echo "| Poppler | $(pdftoppm -v 2>&1 | head -1) |"
  echo
  echo "## 시간 (초, 벽시계)"
  echo
  echo "뒤 실행 ${RUNS}번의 중앙값·최솟값·최댓값과 첫 실행. 첫 실행은 deckc 는 \`cargo build --release\` 바로 뒤 첫 호출, LibreOffice 는 새 빈 프로필(\`-env:UserInstallation=file://{새 임시 폴더}\`)로 한 첫 호출이다. 운영체제 파일 캐시는 비우지 않았다(\`purge\` 는 관리자 권한이 필요하다). 그래서 첫 실행 값은 \"처음 부른 때\" 이지 \"디스크 캐시가 빈 때\" 가 아니다. 뒤 실행 ${RUNS}번은 첫 실행의 프로필을 다시 쓴다."
  echo
  echo "| 단계 | 중앙값 | 최솟값 | 최댓값 | 첫 실행 | 명령 |"
  echo "|---|---|---|---|---|---|"
  row "deckc 1. 배치·린트·.pptx 쓰기" build "$DECKC build $DECK --out $B/out/deckc/bench.pptx"
  row "deckc 2. PNG 30장" preview "$DECKC preview $DECK --out-dir $B/out/deckc/png"
  row "LibreOffice 1. .pptx 읽고 배치해 다시 쓰기" pptx "soffice --headless $LO_ENV_SHOWN --convert-to pptx --outdir $B/out/lo $B/in/bench.pptx"
  row "LibreOffice 2a. .pptx → PDF" pdf "soffice --headless $LO_ENV_SHOWN --convert-to pdf --outdir $B/out/lo $B/out/lo/bench.pptx"
  row "Poppler 2b. PDF → PNG 30장" png "pdftoppm -r 144 -png $B/out/lo/bench.pdf $B/out/lo/png/p"
  echo
  printf '| 경로 합계(단계 중앙값의 합) | 초 |\n|---|---|\n| deckc (1 + 2) | %.3f |\n| LibreOffice + Poppler (1 + 2a + 2b) | %.3f |\n| 비율 | LibreOffice 경로가 deckc 의 %.1f배 |\n' $DECKC_TOTAL $LO_TOTAL $(( LO_TOTAL / DECKC_TOTAL ))
  echo
  echo "넘침 판정: deckc 는 1 단계의 린트가 한다. LibreOffice 경로에는 없다(LibreOffice 는 넘침을 알려 주지 않는다)."
  echo
  echo "## 외부 의존성"
  echo
  echo "\`otool -L $DECKC\`:"
  echo
  echo '```'
  otool -L "$DECKC"
  echo '```'
  echo
  echo "## 출력 확인"
  echo
  echo "각 명령 뒤에 기대 파일이 있고, 비어 있지 않고, 수정 시각이 그 명령 시작 뒤인지 확인했다(아니면 스크립트가 실패한다)."
  echo
  echo "- deckc: \`$B/out/deckc/bench.pptx\` $(stat -f %z "$B/out/deckc/bench.pptx") 바이트, PNG $(echo "$P" | wc -l | tr -d ' ')장 ($(sips -g pixelWidth -g pixelHeight "$B/out/deckc/png/slide-1.png" | awk '/pixel/ {print $2}' | paste -sd'×' -))"
  echo "- LibreOffice: \`$B/out/lo/bench.pptx\` $(stat -f %z "$B/out/lo/bench.pptx") 바이트, \`$B/out/lo/bench.pdf\` $(stat -f %z "$B/out/lo/bench.pdf") 바이트, PNG $(pngs "$B/out/lo/png" p- | wc -l | tr -d ' ')장 ($(sips -g pixelWidth -g pixelHeight "$B/out/lo/png/p-01.png" | awk '/pixel/ {print $2}' | paste -sd'×' -))"
  echo
  echo "## 읽을 때 주의"
  echo
  echo "- LibreOffice 가 PDF 에 넣은 글꼴: ${LO_FONTS}. 덱과 같은 글꼴로 그렸다(\`FONTCONFIG_FILE=$FC\`, 스파이크와 같은 방법. 이 설정이 없으면 이 기계의 LibreOffice 는 한글이 없는 대체 글꼴로 그려 한글이 빠진다). 스크립트는 다른 글꼴이 들어가면 실패한다."
  echo "- deckc 경로는 넘침 판정(린트)을 포함하고 LibreOffice 경로는 포함하지 않는다."
  echo "- 한 기계에서 잰 값이다. 다른 프로그램이 함께 돌고 있었을 수 있어 최솟값·최댓값을 함께 적었다. 이번 실행의 1분 평균 부하(\`sysctl vm.loadavg\`, 이 기계의 코어 10개): 시작 ${LOAD0}, 끝 ${LOAD1}. 부하가 코어 수보다 크면 두 경로 모두 느려지고 흩어짐이 커진다."
} > "$B/RESULTS.md"
rm -rf "$PROFILE"
echo "$B/RESULTS.md"
