#!/usr/bin/env python3
"""Writes the lint fixtures tests/fixtures/lint/*.json (spec/tests.md 4).

For each of the 13 lint rules: `{rule}.json` produces the rule, `{rule}.boundary.json` sits
just on the other side of its condition and must not produce it. A few boundaries depend on
measured text widths; they are measured with the built deckc (`--deckc PATH`, default
target/debug/deckc) in a temporary folder with the test fonts linked.

Expected reports are written by `UPDATE_EXPECTED=1 cargo test --test lint` and reviewed.
"""
import copy
import json
import os
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.join(HERE, "..")
OUT = os.path.join(ROOT, "tests", "fixtures", "lint")
DECKC = sys.argv[sys.argv.index("--deckc") + 1] if "--deckc" in sys.argv else os.path.join(ROOT, "target", "debug", "deckc")
FONTS = ["Pretendard-Regular.otf", "Pretendard-Bold.otf", "NotoSansKR-Regular.ttf", "NotoSansKR-Bold.ttf"]

R = {"family": "Pretendard", "weight": 400, "file": "fonts/Pretendard-Regular.otf"}
B = {"family": "Pretendard", "weight": 700, "file": "fonts/Pretendard-Bold.otf"}
ST = {"body": {"font": "Pretendard", "size": 16}, "title": {"font": "Pretendard", "size": 32, "weight": 700}}


def deck(*slides):
    return {"version": 1, "fonts": [R, B], "textStyles": copy.deepcopy(ST), "slides": list(slides)}


def slide(*children, **k):
    s = {"padding": 40, "gap": 16, "children": list(children)}
    s.update(k)
    return s


def T(text, **k):
    d = {"type": "text", "style": "body", "text": text}
    d.update(k)
    return d


def chart(**k):
    c = {"type": "chart", "chartType": "bar", "font": "Pretendard", "width": 420, "height": 260, "categories": ["1분기", "2분기", "3분기"], "series": [{"name": "매출", "values": [92, 110, 128]}]}
    c.update(k)
    return c


def table(**k):
    t = {"type": "table", "textStyle": "body", "columns": [2, 1], "rows": [{"cells": ["부문", "매출"]}, {"cells": ["클라우드", "52억"]}]}
    t.update(k)
    return t


class Probe:
    """Runs deckc lint --json on a deck in a folder with the test fonts."""

    def __init__(self):
        self.dir = tempfile.mkdtemp(prefix="deckc-lint-fixtures-")
        os.mkdir(os.path.join(self.dir, "fonts"))
        for f in FONTS:
            os.symlink(os.path.join(os.environ["HOME"], "Library", "Fonts", f), os.path.join(self.dir, "fonts", f))

    def lint(self, d):
        p = os.path.join(self.dir, "probe.json")
        with open(p, "w") as f:
            json.dump(d, f, ensure_ascii=False)
        out = subprocess.run([DECKC, "lint", "probe.json", "--json"], cwd=self.dir, capture_output=True)
        return json.loads(out.stdout)

    def line_width(self, text, style="body", **k):
        """lw of a one-line text: a 0.5pt wide box does not wrap (W < 1), so text-overflow-x reports lw."""
        r = self.lint(deck(slide(T(text, style=style, width=0.5, height=200, **k))))
        for d in r["diagnostics"]:
            if d["rule"] == "text-overflow-x":
                return d["details"]["lineWidth"]
        raise SystemExit(f"no width for {text!r}: {r}")

    def details(self, d, rule):
        r = self.lint(d)
        for x in r["diagnostics"]:
            if x["rule"] == rule:
                return x["details"]
        raise SystemExit(f"no {rule}: {json.dumps(r, ensure_ascii=False)[:500]}")


def main():
    p = Probe()
    cases = {}
    # 1 glyph-missing: Pretendard has no emoji
    cases["glyph-missing"] = deck(slide(T("신제품 출시 🚀", width=300, height=40)))
    cases["glyph-missing.boundary"] = deck(slide(T("신제품 출시 ★", width=300, height=40)))
    # 2 text-overflow-y: two lines in one line of height; boundary: height = lines × lineHeight
    cases["text-overflow-y"] = deck(slide(T("첫째 줄\n둘째 줄", width=300, height=30)))
    cases["text-overflow-y.boundary"] = deck(slide(T("첫째 줄\n둘째 줄", width=300, height=38)))
    # 3 text-overflow-x: a word wider than the box; boundary: the box as wide as the word (+0.6)
    word = "Internationalization"
    lw = p.line_width(word)
    cases["text-overflow-x"] = deck(slide(T(word, width=round(lw - 20, 2), height=60)))
    cases["text-overflow-x.boundary"] = deck(slide(T(word, width=round(lw + 0.6, 2), height=60)))
    # 4 table-overflow-y: rows (2 × (3.6 + 19 + 3.6) = 52.4) in a 40pt box; boundary: 52.4
    cases["table-overflow-y"] = deck(slide(table(width=400, height=40)))
    cases["table-overflow-y.boundary"] = deck(slide(table(width=400, height=52.4)))
    # 5 chart-plot-too-small: 60 × 60 chart; boundary: a chart large enough
    cases["chart-plot-too-small"] = deck(slide(chart(width=40, height=40, legend="none")))
    cases["chart-plot-too-small.boundary"] = deck(slide(chart(legend="none")))
    # 6 chart-value-range: 120 above max 100; boundary: 100
    cases["chart-value-range"] = deck(slide(chart(valueAxis={"max": 100}, series=[{"name": "매출", "values": [92, 100, 120]}])))
    cases["chart-value-range.boundary"] = deck(slide(chart(valueAxis={"max": 100}, series=[{"name": "매출", "values": [92, 100, 100]}])))
    # 7 chart-label-overflow: long category names in a narrow chart (width), a tall value axis
    # in a short chart (spacing); boundary: short names
    cases["chart-label-overflow"] = deck(
        slide(
            chart(width=200, height=200, legend="none", categories=["클라우드 플랫폼", "모바일 서비스", "광고"]),
            chart(width=300, height=90, legend="none", valueAxis={"max": 100, "majorUnit": 10}, series=[{"name": "매출", "values": [12, 35, 64]}]),
        )
    )
    cases["chart-label-overflow.boundary"] = deck(slide(chart(width=200, height=200, legend="none", categories=["클라우드", "모바일", "광고"])))
    # 8 chart-legend-overflow: twelve series in a 360pt bottom legend; boundary: three
    names = ["서울", "부산", "대구", "인천", "광주", "대전", "울산", "세종", "수원", "창원", "고양", "용인"]
    many = [{"name": n, "values": [10 + i, 20 + i, 30 + i]} for i, n in enumerate(names)]
    cases["chart-legend-overflow"] = deck(slide(chart(width=360, height=260, series=many)))
    cases["chart-legend-overflow.boundary"] = deck(slide(chart(width=360, height=260, series=many[:3])))
    # 9 out-of-bounds: wider than the slide; boundary: exactly the content box (880)
    cases["out-of-bounds"] = deck(slide({"type": "box", "fill": "#EEF2FF", "width": 1000, "height": 100, "shrink": 0}))
    cases["out-of-bounds.boundary"] = deck(slide({"type": "box", "fill": "#EEF2FF", "width": 880, "height": 100, "shrink": 0}))
    # 10 outside-parent: a 300pt box in a 200pt card; boundary: 200pt
    card = lambda w: {"type": "box", "id": "card", "fill": "#F3F4F6", "width": 200, "height": 120, "align": "start", "children": [{"type": "box", "fill": "#C7D2FE", "width": w, "height": 40, "shrink": 0}]}
    cases["outside-parent"] = deck(slide(card(300)))
    cases["outside-parent.boundary"] = deck(slide(card(200)))
    # 11 overlap: two absolute cards sharing 20pt; boundary: touching edges
    pos = lambda left: {"type": "box", "fill": "#E0E7FF", "position": "absolute", "inset": {"left": left, "top": 100}, "width": 200, "height": 120}
    cases["overlap"] = deck(slide(pos(100), pos(280)))
    cases["overlap.boundary"] = deck(slide(pos(100), pos(300)))
    # 12 text-ink-outside: Korean title with lineHeight = size; boundary: lineHeight = minLineHeightTop
    ink = lambda lh: deck(slide(T("분기 실적 발표", style="title", lineHeight=lh, width=400, height=lh)))
    mlh = p.details(ink(32), "text-ink-outside")["minLineHeightTop"]
    cases["text-ink-outside"] = ink(32)
    cases["text-ink-outside.boundary"] = deck(slide(T("분기 실적 발표", style="title", lineHeight=mlh, width=400, height=mlh + 10)))
    # 13 text-tight-line: wrap width = lw + 0.2; boundary: lw + 0.5
    line = "Revenue grew 18 percent"
    lw = p.line_width(line)
    cases["text-tight-line"] = deck(slide(T(line, width=round(lw + 0.2, 3), height=40)))
    cases["text-tight-line.boundary"] = deck(slide(T(line, width=round(lw + 0.5, 3), height=40)))

    os.makedirs(OUT, exist_ok=True)
    for name, d in cases.items():
        with open(os.path.join(OUT, name + ".json"), "w") as f:
            f.write(json.dumps(d, ensure_ascii=False, indent=1) + "\n")
    print(len(cases), "lint fixtures")


if __name__ == "__main__":
    main()
