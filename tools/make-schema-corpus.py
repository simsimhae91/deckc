#!/usr/bin/env python3
"""Writes the schema corpus tests/schema/{valid,invalid}/*.json (spec/tests.md 3).

Each invalid deck breaks one constraint of deck.schema.json (or several, for the "multi-*"
decks); its expected path/keyword/schemaPath/location are kept in *.expected.json, written by
`UPDATE_EXPECTED=1 cargo test --test schema` and reviewed by hand.
"""
import copy
import json
import os

ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "tests", "schema")
R = {"family": "Pretendard", "weight": 400, "file": "fonts/Pretendard-Regular.otf"}
B = {"family": "Pretendard", "weight": 700, "file": "fonts/Pretendard-Bold.otf"}
NR = {"family": "Noto Sans KR", "weight": 400, "file": "fonts/NotoSansKR-Regular.ttf"}
ST = {"body": {"font": "Pretendard", "size": 16}, "title": {"font": "Pretendard", "size": 32, "weight": 700, "lineHeight": 40}}


def deck(children, **slide):
    s = {"padding": 40, "gap": 12, "children": children}
    s.update(slide)
    return {"version": 1, "fonts": [R, B], "textStyles": copy.deepcopy(ST), "slides": [s]}


def T(text, **k):
    d = {"type": "text", "style": "body", "text": text}
    d.update(k)
    return d


TABLE = {"type": "table", "textStyle": "body", "columns": [2, 1], "headerRows": 1, "rows": [{"cells": ["부문", "매출"]}, {"cells": ["클라우드", "52억"]}]}
CHART = {"type": "chart", "chartType": "bar", "font": "Pretendard", "width": 400, "height": 240, "categories": ["1분기", "2분기"], "series": [{"name": "매출", "values": [92, 110]}]}


def with_(base, **k):
    d = copy.deepcopy(base)
    d.update(k)
    return d


valid = {
    "minimal": {"version": 1, "fonts": [R], "slides": [{}]},
    "text-style": deck([T("분기 실적 보고")]),
    "text-runs": deck([{"type": "text", "style": "body", "runs": [{"text": "매출 "}, {"text": "128억", "weight": 700, "color": "#4F46E5"}]}]),
    "text-inline-values": deck([{"type": "text", "font": "Pretendard", "size": 12.5, "lineHeight": 18, "color": "#111827", "align": "right", "text": "Revenue up 18%"}]),
    "text-newline": deck([T("첫 문단\n둘째 문단\n\n넷째 문단")]),
    "size-custom": dict(deck([T("넓은 화면")]), size={"width": 1000.25, "height": 600}),
    "background": deck([T("배경색")], background="#0F172A"),
    "box-nested": deck([{"type": "box", "direction": "row", "gap": {"row": 4, "column": 8}, "padding": {"top": 8, "right": 12, "bottom": 8, "left": 12}, "fill": "#EEF2FF", "radius": 12, "border": {"width": 1, "color": "#C7D2FE"}, "children": [T("왼쪽", grow=1, basis=0), T("오른쪽", grow=1, basis=0)]}]),
    "grid": deck([T("머리", column={"start": 1, "span": 2}), T("왼쪽"), T("오른쪽", column={"start": 2}, row={"start": 2})], display="grid", columns=["1fr", "2fr"], rows=[40, "auto"]),
    "percent-size": deck([T("절반 폭", width="50%", maxWidth="100%", minHeight="0%")]),
    "absolute": deck([T("오른쪽 위 꼬리표", position="absolute", inset={"top": 16, "right": 16}, allowOverlap=True)]),
    "line-both": deck([{"type": "line", "orientation": "horizontal", "stroke": {"width": 2, "color": "#9CA3AF"}}, {"type": "line", "orientation": "vertical", "height": 120, "stroke": {"width": 0.75, "color": "#9CA3AF"}}]),
    "image-png-contain": deck([{"type": "image", "src": "assets/speaker.png", "width": 240, "height": 180, "alt": "스마트 스피커"}]),
    "image-jpg-cover": deck([{"type": "image", "src": "assets/skyline.jpg", "width": 480, "height": 160, "fit": "cover"}]),
    "table": deck([TABLE]),
    "table-rich-cells": deck([with_(TABLE, rows=[{"cells": ["부문", {"text": "매출", "align": "right"}]}, {"fill": "#F9FAFB", "minHeight": 30, "cells": [{"runs": [{"text": "클라우드", "weight": 700}]}, {"text": "52억", "fill": "#ECFDF5", "color": "#047857"}]}], cellPadding=6, border={"width": 0.75, "color": "#E5E7EB"}, headerFill="#F3F4F6")]),
    "table-no-border": deck([with_(TABLE, border={"width": 0, "color": "#FFFFFF"})]),
    "chart-bar": deck([CHART]),
    "chart-line-axis": deck([with_(CHART, chartType="line", legend="right", lineWidth=3, valueAxis={"min": 0, "max": 150, "majorUnit": 50})]),
    "chart-colors": deck([with_(CHART, legend="none", gapWidth=120, series=[{"name": "매출", "values": [92, 110], "color": "#0EA5E9"}, {"name": "이익", "values": [12, 15]}])]),
    "two-fonts": dict(deck([T("한글 본문", font="Noto Sans KR", size=16, style=None)]), fonts=[R, B, NR]),
    "ids": deck([T("제목", id="title"), {"type": "box", "id": "card-1", "children": [T("본문", id="card-1.body")]}], id="cover"),
    "int-as-float": dict(deck([T("버전 1.0")]), version=1.0),
    "builtin-fonts": dict(deck([T("내장 글꼴 Built-in font")]), fonts=[{"family": "Pretendard", "weight": 400}, {"family": "Pretendard", "weight": 700}]),
}
# "style": None means: drop the key
for v in valid.values():
    for s in v["slides"]:
        for c in s.get("children", []):
            if c.get("style", "") is None:
                del c["style"]

invalid = {
    # missing required properties
    "missing-version": {"fonts": [R], "slides": [{}]},
    "missing-slides": {"version": 1, "fonts": [R]},
    "missing-font-family": dict(deck([T("가")]), fonts=[{"weight": 400, "file": "fonts/Pretendard-Regular.otf"}]),
    "line-missing-orientation": deck([{"type": "line", "stroke": {"width": 1, "color": "#000000"}}]),
    "image-missing-src": deck([{"type": "image", "width": 10, "height": 10}]),
    "table-missing-rows": deck([{"type": "table", "columns": [1]}]),
    "chart-missing-series": deck([{"type": "chart", "chartType": "bar", "categories": ["가"]}]),
    # unknown properties
    "unknown-root": dict(deck([T("가")]), author="재무팀"),
    "unknown-text-prop": deck([T("가", colour="#000000")]),
    "unknown-slide-prop": deck([T("가")], title="표지"),
    # enums
    "version-2": dict(deck([T("가")]), version=2),
    "weight-500": dict(deck([T("가")]), fonts=[R, {"family": "Pretendard", "weight": 500, "file": "fonts/Pretendard-Bold.otf"}]),
    "type-typo": deck([{"type": "textbox", "text": "가"}]),
    "align-justify": deck([T("가", align="justify")]),
    "chart-type-pie": deck([with_(CHART, chartType="pie")]),
    "legend-top": deck([with_(CHART, legend="top")]),
    # patterns
    "color-short": deck([T("가", color="#FFF")]),
    "id-slash": deck([T("가", id="a/b")]),
    "image-gif": deck([{"type": "image", "src": "assets/logo.gif", "width": 10, "height": 10}]),
    "percent-over": deck([T("가", width="100.5%")]),
    "track-bad": deck([T("가")], display="grid", columns=["1.5x"]),
    # ranges
    "size-zero": deck([T("가", size=0)]),
    "negative-width": deck([T("가", width=-10)]),
    "columns-empty": deck([with_(TABLE, columns=[])]),
    "grid-start-zero": deck([T("가", column={"start": 0})], display="grid", columns=["1fr"]),
    "border-too-thin": deck([with_(TABLE, border={"width": 0.001, "color": "#000000"})]),
    # multipleOf
    "size-quarter": deck([T("가", size=12.25)]),
    # text/runs: both, neither
    "text-and-runs": deck([{"type": "text", "style": "body", "text": "가", "runs": [{"text": "나"}]}]),
    "text-neither": deck([{"type": "text", "style": "body"}]),
    "cell-both": deck([with_(TABLE, rows=[{"cells": [{"text": "가", "runs": [{"text": "나"}]}, "다"]}])]),
    # empty row placement, blank category
    "row-empty": deck([T("가", row={})], display="grid", columns=["1fr"]),
    "category-blank": deck([with_(CHART, categories=["1분기", "   "])]),
    "category-filler": deck([with_(CHART, categories=["1분기", "ㅤ"])]),
    "series-name-empty": deck([with_(CHART, series=[{"name": "", "values": [1, 2]}])]),
    # several violations in one document
    "multi-two-props": deck([T("가", colour="#000000", size=0)]),
    "multi-slides": {"version": 1, "fonts": [R], "slides": [{"children": [T("가", align="justify")]}, {"children": [{"type": "box", "fill": "red"}]}]},
    "multi-root-and-node": dict(deck([T("가", id="a/b")]), version=3),
    "multi-fonts": dict(deck([T("가")]), fonts=[{"family": "", "weight": 300, "file": ""}]),
    "multi-chart": deck([with_(CHART, chartType="area", categories=[], series=[])]),
}

for kind, table in (("valid", valid), ("invalid", invalid)):
    d = os.path.join(ROOT, kind)
    os.makedirs(d, exist_ok=True)
    for name, doc in table.items():
        with open(os.path.join(d, name + ".json"), "w") as f:
            f.write(json.dumps(doc, ensure_ascii=False, indent=1) + "\n")
print(len(valid), "valid,", len(invalid), "invalid")
