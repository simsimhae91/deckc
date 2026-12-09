#!/usr/bin/env python3
"""Writes tests/fixtures/bench.json (spec/tests.md 7): 30 slides that repeat the showcase's slides in
order, with every id given a "-{round}" suffix after the first round so ids stay unique.

    python3 tools/make-bench.py
"""
import copy
import json
import os

ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..")
SLIDES = 30


def suffix_ids(node, tag):
    if isinstance(node, dict):
        if isinstance(node.get("id"), str):
            node["id"] += tag
        for v in node.values():
            suffix_ids(v, tag)
    elif isinstance(node, list):
        for v in node:
            suffix_ids(v, tag)


def main():
    with open(os.path.join(ROOT, "tests", "fixtures", "showcase.json"), encoding="utf-8") as f:
        deck = json.load(f)
    base = deck["slides"]
    slides = []
    for i in range(SLIDES):
        s = copy.deepcopy(base[i % len(base)])
        rnd = i // len(base)
        if rnd:
            suffix_ids(s, f"-{rnd + 1}")
        slides.append(s)
    deck["slides"] = slides
    with open(os.path.join(ROOT, "tests", "fixtures", "bench.json"), "w", encoding="utf-8") as f:
        f.write(json.dumps(deck, ensure_ascii=False, indent=1) + "\n")


if __name__ == "__main__":
    main()
