# deckc

[![CI](https://github.com/simsimhae91/deckc/actions/workflows/ci.yml/badge.svg)](https://github.com/simsimhae91/deckc/actions/workflows/ci.yml)

**English** · [한국어](README.ko.md)

deckc is a single executable that turns a deck written in JSON into a `.pptx` you can edit directly in PowerPoint, plus a PNG preview of each slide. It needs no browser, LibreOffice, Node or Python, and no font files to get started: the Pretendard font (Latin and Korean) is built in.

## Install

Prebuilt binaries; no Rust toolchain needed.

```sh
# macOS and Linux (x86_64, arm64): installs to ~/.local/bin
curl -fsSL https://raw.githubusercontent.com/simsimhae91/deckc/main/install.sh | sh

# Homebrew (macOS and Linux)
brew tap simsimhae91/deckc https://github.com/simsimhae91/deckc && brew install simsimhae91/deckc/deckc
```

Windows: download `deckc-x86_64-pc-windows-msvc.zip` from [Releases](https://github.com/simsimhae91/deckc/releases/latest) and put `deckc.exe` on your PATH.

- **Release binaries:** macOS arm64 and x86_64; Linux x86_64 and arm64, statically linked (musl), so they run on any distribution, CI runner or container; Windows x86_64.
- **CI:** the full test suite on Linux x86_64 and macOS arm64. On Windows x86_64 the binary is built and builds the example deck.

### Agent skill

deckc ships a skill that teaches a coding agent the whole loop (schema, lint until clean, look at previews, build):

```text
/plugin install deckc --marketplace simsimhae91/deckc        # Claude Code
npx skills add simsimhae91/deckc                            # Codex, Cursor, Claude Code and other agents
```

On Claude Code older than 2.1.275, run `/plugin marketplace add simsimhae91/deckc` and then `/plugin install deckc@deckc`. The skill is [`skills/deckc/SKILL.md`](skills/deckc/SKILL.md); it installs deckc itself if the binary is missing. Then ask: *"Make a 5-slide deck about our Q3 results with deckc."*

### First deck

```sh
curl -fsSLO https://raw.githubusercontent.com/simsimhae91/deckc/main/examples/hello.json
deckc build hello.json --out hello.pptx
deckc preview hello.json --out-dir png       # png/slide-1.png
```

[`examples/hello.json`](examples/hello.json) declares its fonts without files, so it uses the built-in Pretendard.

## What it does

- **Catches overflow before it ships.** Text that overflows its box, elements that overlap, and elements that leave the slide or their parent are reported with the element id and exact coordinates in points. If there is an error, no `.pptx` is written.
- **Writes native objects.** Text boxes, shapes, lines, pictures, tables and charts are all objects PowerPoint can edit. Tables are `a:tbl`; charts are native charts with their data sheet embedded.
- **Previews come from the same layout.** Line breaks, glyph positions, tables and charts are drawn from the same computation that writes the `.pptx`.

https://github.com/user-attachments/assets/e755cb0e-d363-4f0f-8882-3a2c87125691

Intro video (22 s): one JSON file becomes an editable slide, and an overflow stops the build. Made with [fframes](https://github.com/dmtrKovalenko/fframes).

## Demo

```sh
git clone https://github.com/simsimhae91/deckc && cd deckc
demo/run.sh
```

With Rust installed, nothing else is needed: the Pretendard font files the decks name are in `fonts/`. The script builds deckc and then:

1. lints, builds and previews the 7-slide showcase deck ([`tests/fixtures/showcase.json`](tests/fixtures/showcase.json)) into `demo/out/showcase.pptx` and `demo/out/png/slide-1.png` … `slide-7.png`. Open the `.pptx` in PowerPoint: every text box, table and chart can be edited.
2. lints a deck that overflows on purpose ([`tests/fixtures/overflow-ko-en.json`](tests/fixtures/overflow-ko-en.json)), then shows that `build` refuses to write it (exit code 1, no file).

Previews of the showcase deck, as `deckc preview` draws them:

| | |
|---|---|
| ![Cover slide](docs/images/showcase-1.png) | ![Line chart slide](docs/images/showcase-3.png) |
| ![Table slide](docs/images/showcase-5.png) | ![Product slide with picture](docs/images/showcase-6.png) |

The overflowing deck, as `deckc lint` reports it:

```text
error[text-overflow-y] slide 1 ko-body: 3 lines need 57.00pt but the box is 40.00pt tall (17.00pt over)
error[overlap] slide 1 card-a: overlaps "card-b" by 20.00x130.00pt
error[out-of-bounds] slide 1 ko-photo: extends past the slide by 50.00pt (right 50.00pt)
error[text-overflow-x] slide 2 en-word: word "Supercalifragilisticexpialidocious" is 232.53pt wide but the wrap width is 120.00pt (112.53pt over)
error[chart-label-overflow] slide 2 en-chart-names: category-label "Infrastructure services" needs 100.60pt but has 52.20pt
…
12 error(s), 3 warning(s)
```

## Build from source

You need a recent stable Rust (2024 edition).

```sh
cargo build --release      # target/release/deckc
cargo install --git https://github.com/simsimhae91/deckc deckc   # or install directly
```

## Usage

```sh
deckc lint deck.json               # diagnostics as human-readable lines
deckc lint --json deck.json        # diagnostics as JSON (format: schema/lint-report.schema.json)
deckc build deck.json --out deck.pptx
deckc preview deck.json --out-dir png    # png/slide-1.png, slide-2.png, … (1920×1080, 144 dpi)
deckc schema                       # the input JSON Schema
```

Font and image paths are relative to the folder that holds the deck file. Pass `-` instead of a deck file to read from stdin; paths are then relative to the current working directory.

### Exit codes

| Code | Meaning |
|---|---|
| 0 | Success (`lint`/`build` found no errors; warnings are allowed) |
| 1 | Lint errors. `build` did not write the file |
| 2 | Command-line usage error |
| 3 | Input error (JSON syntax, schema, unreadable font or image file, …) |
| 4 | Could not write the output file, folder or stdout |

## Workflows

You do not need to write deck JSON by hand. In practice, a coding agent or a script generates the deck JSON and passes it to `deckc`.

### With a coding agent

An agent such as Claude Code or Codex can read the schema, write the deck, and fix layout errors on its own with `deckc lint --json` and `deckc preview`:

1. Read the input schema from `deckc schema`.
2. Write the deck JSON, with the built-in Pretendard or local `.ttf`/`.otf` font files.
3. Run `deckc lint --json deck.json`. Fix every error from the reported `element`, `path`, and `details` fields until the exit code is 0.
4. Run `deckc preview deck.json --out-dir png` and inspect each PNG for spacing and alignment.
5. Run `deckc build deck.json --out deck.pptx` to write the editable `.pptx`.

The [agent skill](#agent-skill) carries these steps. Without it, a prompt you can give an agent:

```text
Create a 5-slide deck in deck.json about <topic> with the built-in Pretendard font.
Run `deckc schema` first and follow the schema.
Run `deckc lint --json deck.json` and fix every error until it exits 0.
Run `deckc preview deck.json --out-dir png` and inspect each PNG to check layout and spacing.
When it looks right, run `deckc build deck.json --out deck.pptx`.
```

### In scripts and CI

Generate deck JSON from a database, API, or CSV and pipe it to `deckc` on stdin (`-`). With stdin, `deckc` resolves font and image paths from the current working directory.

```sh
# Build directly from stdin. Exits 1 and writes no file if any slide overflows.
python3 make_deck.py | deckc build - --out report.pptx

# Check lint JSON in a pipe
python3 make_deck.py | deckc lint --json -

# Or save the JSON once to lint, preview, and build
python3 make_deck.py > deck.json
deckc lint --json deck.json > lint.json
deckc preview deck.json --out-dir png
deckc build deck.json --out report.pptx
```

`deckc build` exits with code 1 and writes no file when lint finds an error. A CI job or scheduled report fails immediately when longer text overflows a box instead of shipping a broken deck. The runner needs only the `deckc` binary (and font files if the deck uses fonts other than the built-in Pretendard), not LibreOffice or a headless browser. In GitHub Actions:

```yaml
- run: curl -fsSL https://raw.githubusercontent.com/simsimhae91/deckc/main/install.sh | sh
- run: python3 make_deck.py | ~/.local/bin/deckc build - --out report.pptx
```

## Deck JSON

A deck declares every font face it uses. A declaration without `file` uses the font built into deckc: `Pretendard` at weight 400 and 700 ([Pretendard](https://github.com/orioncactus/pretendard) 1.3.9, Latin and Korean). Any other font is given as a `.ttf`/`.otf` file, `{ "family": "Inter", "weight": 400, "file": "fonts/Inter-Regular.ttf" }`, with the path relative to the deck file. System fonts are never looked up, so the same deck lays out the same on every machine. Layout and previews are measured with these faces, and the `.pptx` carries the font name (`family`). The machine that opens the deck in PowerPoint needs the same font installed to match the preview; without it, PowerPoint shows a substitute.

```json
{
  "version": 1,
  "fonts": [
    { "family": "Pretendard", "weight": 400 },
    { "family": "Pretendard", "weight": 700 }
  ],
  "textStyles": {
    "title": { "font": "Pretendard", "size": 32, "weight": 700, "lineHeight": 42, "color": "#111827" },
    "body": { "font": "Pretendard", "size": 16, "lineHeight": 24, "color": "#374151" }
  },
  "slides": [
    {
      "id": "intro",
      "padding": 56,
      "gap": 20,
      "children": [
        { "type": "text", "style": "title", "text": "3분기 실적 요약" },
        { "type": "text", "style": "body", "text": "매출 1,284억 원, 전년 대비 18.2% 늘었습니다." },
        {
          "type": "chart", "chartType": "bar", "font": "Pretendard", "height": 260,
          "categories": ["1분기", "2분기", "3분기"],
          "series": [{ "name": "매출", "values": [980, 1102, 1284] }]
        }
      ]
    }
  ]
}
```

- Elements: `box` (fill, border, corner radius, lays out its children), `text` (paragraphs, per-run weight and colour), `line`, `image` (PNG and JPEG, `fit`), `table`, `chart` (`bar` and `line`, legend position).
- Layout: slides and `box` place their children with flex (`direction`, `wrap`, `gap`, `justify`, `align`, `grow`, `shrink`, `basis`) or grid (`columns`, `rows`, `column`, `row`). `position: "absolute"` with `inset` places an element directly. Units are points; the default slide is 960×540 pt.
- Every property and default is in the schema `deckc schema` prints (the same bytes as `schema/deck.schema.json`). Example deck: `tests/fixtures/showcase.json` (7 slides). A deck that overflows on purpose: `tests/fixtures/overflow-ko-en.json`.

## Lint rules

| Rule | Severity | Catches |
|---|---|---|
| `glyph-missing` | error | A character the font does not have |
| `text-overflow-y` | error | Lines × line height exceed the box height |
| `text-overflow-x` | error | A word or glyph that does not fit on a line |
| `table-overflow-y` | error | Row heights add up to more than the table box |
| `chart-plot-too-small`, `chart-value-range`, `chart-label-overflow`, `chart-legend-overflow` | error | Plot area too small, a value outside the axis range, axis or legend text that does not fit |
| `out-of-bounds` | error | Extends past the slide |
| `outside-parent` | error | Extends past the parent box that draws it |
| `overlap` | error | Drawn elements overlap (skipped with `allowOverlap: true`) |
| `text-ink-outside` | warning | Glyph ink slightly outside the box (when the line height is tight) |
| `text-tight-line` | warning | A line fills its width with less than 0.5 pt to spare |

```text
error[text-overflow-y] slide 1 ko-body: 3 lines need 57.00pt but the box is 40.00pt tall (17.00pt over)
error[overlap] slide 1 card-a: overlaps "card-b" by 20.00x130.00pt
error[out-of-bounds] slide 1 ko-photo: extends past the slide by 50.00pt (right 50.00pt)
```

Each `--json` diagnostic carries the slide, the element id, its location in the deck JSON (a JSON Pointer), the element frame and rule-specific numbers (`details`).

## Tests and tools

The tests need the font files `Pretendard-Regular.otf` and `Pretendard-Bold.otf` ([Pretendard](https://github.com/orioncactus/pretendard)) and `NotoSansKR-Regular.ttf` and `NotoSansKR-Bold.ttf` ([Noto Sans KR](https://fonts.google.com/noto/specimen/Noto+Sans+KR)) in one folder: `~/Library/Fonts`, or the folder named by `DECKC_TEST_FONTS`. `tools/fetch-test-fonts.sh <folder>` fills a folder with them (Pretendard from `fonts/`, Noto Sans KR downloaded and checked by SHA-256); CI does this. The OOXML schema tests need `xmllint` (`apt install libxml2-utils` on Linux). `tools/ppt-check.sh` also needs Microsoft PowerPoint. `tools/bench.sh` also needs LibreOffice, Poppler and fontconfig (`brew install fontconfig poppler`).

```sh
cargo test                  # unit and integration tests (on macOS, tests/cli.rs also uses sandbox-exec to show no network use and no other programs run)
tools/ppt-check.sh          # export the .pptx to PDF with Microsoft PowerPoint and measure it against the preview → tools/out/compare.md
tools/bench.sh              # time against a LibreOffice + Poppler pipeline → bench/RESULTS.md
```

- `tools/ppt-check.sh` drives PowerPoint.app with AppleScript, so run it from a terminal yourself. It builds the showcase deck and `tests/fixtures/ppt-text.json` (text, table and chart cases), then measures line breaks, glyph ink, table rules, pictures, chart bars and labels, whole-slide pixels and colours. The measuring program is `tools/compare`, a separate program that compiles in deckc's own layout code. `tools/compare-selftest.sh` checks that it catches planted differences.
- `tools/make-assets.py` makes the test pictures, and `tools/make-bench.py` makes the benchmark deck.
- Benchmark (30 slides, Apple M4, see [bench/RESULTS.md](bench/RESULTS.md) for the conditions): writing the `.pptx` and 30 PNGs takes deckc about 1 s; LibreOffice + Poppler take about 30 s for the same deck drawn with the same font.

## Known limitations

- Fonts are the built-in Pretendard or TrueType/OpenType files; system fonts are not looked up by name. `weight` is 400 (regular) or 700 (bold) only, and both must be upright fonts (an italic font file is the input error `font-weight-mismatch`).
- Font and image files are opened by the path as written (the OS follows symbolic links). Error messages and duplicate-image detection use the path with `.` and `..` resolved lexically. So if `link/../a.png` and `a.png` point to different files but normalise to the same path, they count as one picture, and the file that appears first in the deck is used in both the preview and the `.pptx`. Whether a file can be read is checked per element, with the path written on that element (`image-unreadable`).
- An element with `position: "absolute"` ignores `column` and `row` even inside a grid; its `inset` and percentage sizes are relative to the parent box (including padding).
- Charts are vertical bars and lines only.
- Text cells (`<t>`) of the Excel sheet embedded in a chart carry `xml:space="preserve"` to keep leading and trailing spaces (what Excel itself writes). The ECMA-376 Transitional XSD (sml.xsd) does not declare that attribute, so XSD validation reports exactly this one error per cell. `tests/pptx.rs` validates the sheet as written and checks that there is no other error.
- Only left-to-right horizontal text is handled. Right-to-left scripts (Arabic and others) are an input error.

## Development notes

Comments in the source and tests that cite sections such as `spec/tests.md 6` or `chart.md 8.3` refer to the design spec used during development. The spec documents are not part of this repository.

## License

[MIT](LICENSE). Not covered by it: the Pretendard fonts in `fonts/`, which are also built into the deckc binary (SIL Open Font License 1.1, [OFL.txt](fonts/OFL.txt); release archives carry it as `LICENSE-Pretendard-OFL.txt`), and the schema files in `tests/ecma376/` ([notice](tests/ecma376/README.md)).
