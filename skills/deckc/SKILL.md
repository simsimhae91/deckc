---
name: deckc
description: Make PowerPoint decks (.pptx) with the deckc CLI. Write the deck as JSON, check it with `deckc lint --json` (text overflow, overlap and out-of-bounds with exact coordinates), look at PNG previews, and build a native, editable .pptx. Use when asked to create, generate or update a presentation, slides, a slide deck or a .pptx, including report decks built from data.
---

# deckc: JSON deck → checked, editable .pptx

deckc is one binary. It reads a deck written in JSON, reports every layout problem with the element id and coordinates, draws a PNG of each slide, and writes a `.pptx` whose text boxes, shapes, tables and charts are native PowerPoint objects. `build` refuses to write a deck that has lint errors.

## 1. Make sure deckc is installed

```sh
deckc --version
```

If the command is not found, install the prebuilt binary (no Rust needed) and use the path it prints if `~/.local/bin` is not on PATH:

```sh
curl -fsSL https://raw.githubusercontent.com/simsimhae91/deckc/main/install.sh | sh   # macOS, Linux
```

On Windows, download `deckc-x86_64-pc-windows-msvc.zip` from https://github.com/simsimhae91/deckc/releases and use `deckc.exe`.

## 2. Read the schema

```sh
deckc schema > deck.schema.json
```

Read it before writing the deck. It holds every element, property, default and unit. Do not guess property names: unknown properties are schema errors.

## 3. Write deck.json

Units are points; the default slide is 960 × 540 pt (16:9). Start from this shape:

```json
{
  "version": 1,
  "fonts": [
    { "family": "Pretendard", "weight": 400 },
    { "family": "Pretendard", "weight": 700 }
  ],
  "textStyles": {
    "title": { "font": "Pretendard", "size": 36, "weight": 700, "lineHeight": 46, "color": "#111827" },
    "body": { "font": "Pretendard", "size": 18, "lineHeight": 27, "color": "#374151" }
  },
  "slides": [
    {
      "id": "cover",
      "padding": 56,
      "gap": 20,
      "children": [
        { "type": "text", "id": "cover-title", "style": "title", "text": "Q3 results" },
        { "type": "text", "id": "cover-body", "style": "body", "text": "Revenue grew 18.2% year over year." }
      ]
    }
  ]
}
```

- Fonts: a declaration without `file` uses the Pretendard font built into deckc (weights 400 and 700; Latin and Korean). For another font, give its `.ttf`/`.otf` path in `file`, relative to the deck file. Only declared faces are used; system fonts are never looked up.
- Elements: `text` (or `runs` for mixed weight and colour), `box` (fill, border, radius; lays out its children), `line`, `image` (PNG/JPEG, `fit`), `table`, `chart` (`bar` or `line`, needs `font`).
- Layout: slides and boxes use flex (`direction`, `gap`, `justify`, `align`, `grow`, `basis`, `wrap`) or grid (`display: "grid"`, `columns`, `rows`, child `column`/`row`). `position: "absolute"` with `inset` places an element directly.
- Give every element an `id`: diagnostics name elements by id, which makes fixing them direct.
- Image paths are relative to the deck file. With `-` (stdin) as the deck, paths are relative to the current directory.

## 4. Lint until it exits 0

```sh
deckc lint --json deck.json
```

Exit codes: 0 no errors (warnings allowed), 1 lint errors, 3 input error (JSON syntax, schema, unreadable font or image). Each diagnostic has `rule`, `slide`, `element`, `path` (JSON Pointer into the deck), `frame` and rule-specific `details`. Fix the deck at `path`, then lint again. Typical fixes:

| rule | fix |
|---|---|
| `text-overflow-y` | shorten the text, lower `size`/`lineHeight`, or give the box more height (`details` has the lines and the points over) |
| `text-overflow-x` | a word is wider than the box: widen it or lower the size |
| `overlap`, `outside-parent`, `out-of-bounds` | change sizes, `gap`, padding or layout so elements fit; `allowOverlap: true` only for intended layering |
| `chart-*` | give the chart more `height`/`width`, shorter labels, or a different `legend` position |
| `glyph-missing` | the font lacks a character: use a font that has it |
| `schema` | the deck does not match `deckc schema`: `details.keyword` and `path` say where |

Do not stop while lint reports an error; `build` will not write the file.

## 5. Look at the previews

```sh
deckc preview deck.json --out-dir png
```

Open every `png/slide-N.png` (1920 × 1080) and check spacing, alignment and hierarchy. Lint catches overflow, not taste: fix crowded or unbalanced slides, then lint again.

## 6. Build

```sh
deckc build deck.json --out deck.pptx
```

Report the path of the `.pptx` and the previews. The `.pptx` names the font family; a PowerPoint without Pretendard installed shows a substitute font, so mention that if the deck will be opened elsewhere.

## Decks from data

Generate the JSON with a script and pipe it in:

```sh
python3 make_deck.py | deckc lint --json -
python3 make_deck.py | deckc build - --out report.pptx
```

`build` exits 1 and writes nothing when the data makes text overflow, so a scheduled job fails instead of shipping a broken deck.
