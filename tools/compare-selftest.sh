#!/bin/zsh
# Self-test of the comparison tool (tools/compare) on pictures with a known answer. deckc previews of a
# probe deck are compared with themselves, where every pixel check must pass, and with pictures made to
# differ, where the check named must fail:
#
#   self      the probe's own previews: 이미지, 차트 막대·선, 색, 슬라이드 전체 pass
#   blank     slide 1 (a full-slide low-contrast photo) and slide 4 (a 100 × 100 pt picture whose only
#             content is a low-contrast subject) replaced by white: 이미지 fails on each one's content
#   narrow    the line chart 6 pt narrower, so its shallow bends (slope differences 0.1–0.5) move up to
#             3 pt along x: 차트 막대·선 fails on an interior point's x
#   frac      a 960 × 72.25 pt deck (a pixel height rounded up) against itself: 색 passes
#
# The probe also holds a picture with a white margin inside its frame, a connector covered by a later
# white box, a grey line chart with one category (no segment to draw) and a line chart in the
# gridlines' own colour (#E5E7EB); the self case shows neither is reported as a difference. Words are not part of this
# test (an xhtml with empty pages), so the text and chart-label sections are not read.
set -euo pipefail
ROOT=${0:A:h:h}
cd "$ROOT"
cargo build --release --quiet
(cd tools/compare && cargo build --release --quiet)
DECKC=$ROOT/target/release/deckc
COMPARE=$ROOT/tools/compare/target/release/deckc-compare
W=$(mktemp -d "${TMPDIR:-/tmp}/deckc-selftest.XXXXXX")
[[ -n ${KEEP:-} ]] && echo "work: $W" || trap 'rm -rf "$W"' EXIT
mkdir -p "$W/fonts"
ln -s "$HOME/Library/Fonts/Pretendard-Regular.otf" "$W/fonts/Pretendard-Regular.otf"

python3 -I - "$W" <<'EOF'
import json, sys, struct, zlib
w = sys.argv[1]

def png(path, width, height, px):
    raw = b''.join(b'\0' + bytes(c for x in range(width) for c in px(x, y)) for y in range(height))
    chunk = lambda t, c: struct.pack('>I', len(c)) + t + c + struct.pack('>I', zlib.crc32(t + c) & 0xffffffff)
    open(path, 'wb').write(b'\x89PNG\r\n\x1a\n' + chunk(b'IHDR', struct.pack('>IIBBBBB', width, height, 8, 2, 0, 0, 0)) + chunk(b'IDAT', zlib.compress(raw)) + chunk(b'IEND', b''))

# a low-contrast "photo": near-white gradient with a soft grey figure, within 12 of white at its border
def lowc(x, y):
    g = 247 + (x * 6 // 480) % 4
    dx, dy = (x - 480) / 160, (y - 300) / 220
    if dx * dx + dy * dy < 1:
        g = 214
    return (g, g, g - 2)
png(f'{w}/lowc.png', 960, 540, lowc)

# a striped picture inside a white margin of 3 px (3 pt as placed), inside the edge search window
def framed(x, y):
    if x < 3 or y < 3 or x >= 397 or y >= 237:
        return (255, 255, 255)
    return (40 + (x // 20) % 2 * 120, 90, 160 - (y // 16) % 2 * 60)
png(f'{w}/framed.png', 400, 240, framed)

# a 100 × 100 picture, white but for one pale 50 × 50 subject (#F5F5F5: 10 from white, so the edge and
# whole-slide checks cannot see it go missing)
def subject(x, y):
    return (245, 245, 245) if 25 <= x < 75 and 25 <= y < 75 else (255, 255, 255)
png(f'{w}/subject.png', 100, 100, subject)

font = [{"family": "Pretendard", "weight": 400, "file": "fonts/Pretendard-Regular.otf"}]
abs_ = lambda **k: dict(position="absolute", **k)
def chart(width):
    return dict(type="chart", id="bends", chartType="line", font="Pretendard", labelSize=12, legend="none", lineWidth=2.5,
                categories=["A", "B", "C", "D", "E"], series=[{"name": "s", "values": [10, 20, 24, 34, 38], "color": "#4F46E5"}],
                **abs_(inset={"left": 40, "top": 40}, width=width, height=440))
probe = {"version": 1, "fonts": font, "slides": [
    {"children": [dict(type="image", id="lowc", src="lowc.png", fit="cover", **abs_(inset={"left": 0, "top": 0}, width=960, height=540))]},
    {"children": [
        dict(type="image", id="framed", src="framed.png", **abs_(inset={"left": 100, "top": 100}, width=400, height=240)),
        dict(type="line", id="conn", orientation="horizontal", stroke={"width": 2, "color": "#1F2937"}, **abs_(inset={"left": 80, "top": 420}, width=800)),
        dict(type="box", id="cover", fill="#FFFFFF", **abs_(inset={"left": 300, "top": 400}, width=120, height=40)),
    ]},
    {"children": [chart(880)]},
    {"children": [dict(type="image", id="subject", src="subject.png", **abs_(inset={"left": 300, "top": 200}, width=100, height=100)),
                  dict(type="chart", id="one", chartType="line", font="Pretendard", labelSize=12, legend="none", categories=["A"],
                       series=[{"name": "s", "values": [5], "color": "#9CA3AF"}], **abs_(inset={"left": 500, "top": 100}, width=300, height=300))]},
    {"children": [dict(type="chart", id="pale", chartType="line", font="Pretendard", labelSize=12, legend="none", lineWidth=2,
                       categories=["A", "B", "C", "D"], series=[{"name": "s", "values": [10, 30, 20, 40], "color": "#E5E7EB"},
                                                                {"name": "t", "values": [15, 35, 25, 45], "color": "#D6DAE0"}],
                       **abs_(inset={"left": 40, "top": 40}, width=880, height=440))]},
]}
json.dump(probe, open(f'{w}/probe.json', 'w'))
probe["slides"][2]["children"][0] = chart(874)
json.dump(probe, open(f'{w}/narrow.json', 'w'))
json.dump({"version": 1, "fonts": font, "size": {"width": 960, "height": 72.25}, "slides": [
    {"children": [dict(type="box", id="band", fill="#E6E6E6", **abs_(inset={"left": 20, "top": 20}, width=920, height=40))]}]},
    open(f'{w}/frac.json', 'w'))
png(f'{w}/white.png', 1920, 1080, lambda x, y: (255, 255, 255))
EOF

cd "$W"
for d in probe narrow frac; do "$DECKC" preview "$d.json" --out-dir "$d" >/dev/null; done
pages() { print -n '<doc>'; repeat $1 print -n '<page w="960" h="540"></page>'; print '</doc>'; }
pages 5 > empty5.xhtml
pages 1 > empty1.xhtml
mkdir -p b-self b-blank b-narrow b-frac
for n in 1 2 3 4 5; do
  cp "probe/slide-$n.png" "b-self/p-$n.png"
  cp "probe/slide-$n.png" "b-blank/p-$n.png"
  cp "narrow/slide-$n.png" "b-narrow/p-$n.png"
done
cp white.png b-blank/p-1.png
cp white.png b-blank/p-4.png
cp frac/slide-1.png b-frac/p-1.png

result=0
section() { grep -E "^\| $2.*\| [0-9]+ \|$" "$1" | cut -d'|' -f5 | tr -d ' '; }
expect() {  # case, report, section, want (pass|fail), pattern a failure must match
  local got=$(section "$2" "$3")
  local ok=0
  if [[ $4 == pass ]]; then [[ $got == 0 ]] && ok=1; else [[ $got != 0 ]] && grep -qE "실패: .*$5" "$2" && ok=1; fi
  if (( ok )); then echo "ok    $1: $3 $4"; else echo "FAIL  $1: $3 should $4 (failures: $got)"; grep -E "실패: " "$2" | grep -v "글자" | head -5; result=1; fi
}
for c in self blank narrow; do "$COMPARE" probe.json probe "b-$c" empty5.xhtml "out-$c" probe >/dev/null || true; done
"$COMPARE" frac.json frac b-frac empty1.xhtml out-frac frac >/dev/null || true
for s in 이미지 "차트 막대" 색 슬라이드; do expect self out-self/probe.md "$s" pass; done
grep -E "참고: .*(framed|conn|one |pale)" out-self/probe.md | sed 's/^/      /' || true
expect blank out-blank/probe.md 이미지 fail "lowc 내용"
expect blank out-blank/probe.md 이미지 fail "subject 내용"
expect narrow out-narrow/probe.md "차트 막대" fail "점 [234] x"
expect frac out-frac/frac.md 색 pass
exit $result
