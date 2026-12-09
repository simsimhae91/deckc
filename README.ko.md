# deckc

[![CI](https://github.com/simsimhae91/deckc/actions/workflows/ci.yml/badge.svg)](https://github.com/simsimhae91/deckc/actions/workflows/ci.yml)

[English](README.md) · **한국어**

JSON 으로 쓴 덱을 PowerPoint 에서 바로 고칠 수 있는 `.pptx` 와 슬라이드별 PNG 프리뷰로 만드는 단일 실행 파일이다. 브라우저·LibreOffice·Node·Python 없이 돌고, 처음 쓸 때 글꼴 파일도 필요 없다. Pretendard 글꼴(영문·한글)이 바이너리에 들어 있다.

## 설치

미리 빌드한 바이너리라 Rust 가 없어도 된다.

```sh
# macOS, Linux (x86_64, arm64): ~/.local/bin 에 설치
curl -fsSL https://raw.githubusercontent.com/simsimhae91/deckc/main/install.sh | sh

# Homebrew (macOS, Linux)
brew tap simsimhae91/deckc https://github.com/simsimhae91/deckc && brew install simsimhae91/deckc/deckc
```

Windows 는 [Releases](https://github.com/simsimhae91/deckc/releases/latest) 에서 `deckc-x86_64-pc-windows-msvc.zip` 을 받아 `deckc.exe` 를 PATH 에 둔다.

- **릴리스 바이너리:** macOS arm64·x86_64, Linux x86_64·arm64(정적 링크한 musl 빌드라 배포판·CI 러너·컨테이너를 가리지 않는다), Windows x86_64.
- **CI:** Linux x86_64 와 macOS arm64 에서 시험 전체를 돌린다. Windows x86_64 에서는 바이너리를 빌드하고 그 바이너리로 예제 덱을 만든다.

### 에이전트 스킬

코딩 에이전트에게 스키마 확인, 린트 오류가 없어질 때까지 고치기, 프리뷰 보기, 빌드까지의 순서를 알려 주는 스킬이 함께 들어 있다.

```text
/plugin install deckc --marketplace simsimhae91/deckc        # Claude Code
npx skills add simsimhae91/deckc                            # Codex, Cursor, Claude Code 등
```

Claude Code 2.1.275 보다 오래된 버전에서는 `/plugin marketplace add simsimhae91/deckc` 다음에 `/plugin install deckc@deckc` 를 친다. 스킬 파일은 [`skills/deckc/SKILL.md`](skills/deckc/SKILL.md) 이고, deckc 가 없으면 스킬이 먼저 설치한다. 그다음 *"deckc 로 3분기 실적 덱 5장 만들어 줘"* 처럼 시키면 된다.

### 첫 덱

```sh
curl -fsSLO https://raw.githubusercontent.com/simsimhae91/deckc/main/examples/hello.json
deckc build hello.json --out hello.pptx
deckc preview hello.json --out-dir png       # png/slide-1.png
```

[`examples/hello.json`](examples/hello.json) 은 글꼴을 파일 없이 선언하므로 내장 Pretendard 를 쓴다.

## 하는 일

- **넘침을 미리 잡는다.** 글자가 상자를 넘치거나, 요소가 겹치거나, 슬라이드·부모 밖으로 나가면 요소 id 와 정확한 pt 좌표로 알려 준다. 오류가 있으면 `.pptx` 를 쓰지 않는다.
- **네이티브 개체로 쓴다.** 글상자·도형·선·그림·표·차트가 모두 PowerPoint 에서 고칠 수 있는 개체다. 표는 `a:tbl`, 차트는 데이터 시트가 든 네이티브 차트다.
- **프리뷰는 같은 배치에서 나온다.** 줄바꿈·글자 위치·표·차트를 `.pptx` 와 같은 계산으로 그린다.

https://github.com/user-attachments/assets/e755cb0e-d363-4f0f-8882-3a2c87125691

소개 영상(22초): JSON 파일 하나가 고칠 수 있는 슬라이드가 되고, 넘치면 빌드가 멈춘다. [fframes](https://github.com/dmtrKovalenko/fframes)로 만들었다.

## 데모

```sh
git clone https://github.com/simsimhae91/deckc && cd deckc
demo/run.sh
```

Rust 만 있으면 된다. 덱이 가리키는 Pretendard 글꼴 파일은 `fonts/` 에 들어 있다. 스크립트는 deckc 를 만든 뒤 다음을 한다.

1. 7장짜리 쇼케이스 덱([`tests/fixtures/showcase.json`](tests/fixtures/showcase.json))을 린트하고, `demo/out/showcase.pptx` 와 `demo/out/png/slide-1.png` … `slide-7.png` 로 만든다. `.pptx` 를 PowerPoint 에서 열면 글상자·표·차트를 모두 고칠 수 있다.
2. 일부러 넘치게 만든 덱([`tests/fixtures/overflow-ko-en.json`](tests/fixtures/overflow-ko-en.json))을 린트하고, `build` 가 이 덱을 쓰지 않는 것(종료 코드 1, 파일 없음)을 보여 준다.

`deckc preview` 가 그린 쇼케이스 덱:

| | |
|---|---|
| ![표지](docs/images/showcase-1.png) | ![꺾은선 차트](docs/images/showcase-3.png) |
| ![표](docs/images/showcase-5.png) | ![그림이 든 제품 소개](docs/images/showcase-6.png) |

넘치는 덱을 `deckc lint` 가 알리는 모양:

```text
error[text-overflow-y] slide 1 ko-body: 3 lines need 57.00pt but the box is 40.00pt tall (17.00pt over)
error[overlap] slide 1 card-a: overlaps "card-b" by 20.00x130.00pt
error[out-of-bounds] slide 1 ko-photo: extends past the slide by 50.00pt (right 50.00pt)
error[text-overflow-x] slide 2 en-word: word "Supercalifragilisticexpialidocious" is 232.53pt wide but the wrap width is 120.00pt (112.53pt over)
error[chart-label-overflow] slide 2 en-chart-names: category-label "Infrastructure services" needs 100.60pt but has 52.20pt
…
12 error(s), 3 warning(s)
```

## 소스에서 빌드

최신 안정판 Rust(2024 에디션)가 필요하다.

```sh
cargo build --release      # target/release/deckc
cargo install --git https://github.com/simsimhae91/deckc deckc   # 또는 바로 설치
```

## 쓰기

```sh
deckc lint deck.json               # 진단을 사람이 읽는 줄로
deckc lint --json deck.json        # 진단을 JSON 으로 (형식: schema/lint-report.schema.json)
deckc build deck.json --out deck.pptx
deckc preview deck.json --out-dir png    # png/slide-1.png, slide-2.png, … (1920×1080, 144 dpi)
deckc schema                       # 입력 JSON Schema
```

글꼴·그림 경로는 덱 파일이 있는 폴더 기준이다. 덱 파일 자리에 `-` 를 주면 stdin 에서 읽고, 이때 경로는 현재 작업 폴더 기준이다.

### 종료 코드

| 코드 | 뜻 |
|---|---|
| 0 | 성공(`lint`/`build` 는 오류 0개, 경고는 있어도 됨) |
| 1 | 린트 오류가 있다. `build` 는 파일을 쓰지 않았다 |
| 2 | 명령줄 사용 오류 |
| 3 | 입력 오류(JSON 문법, 스키마, 글꼴·그림 파일을 읽지 못함 등) |
| 4 | 출력 파일·폴더·stdout 에 쓰지 못했다 |

## 활용 예시

덱 JSON 을 손으로 다 쓸 필요는 없다. 보통은 코딩 에이전트나 스크립트가 덱 JSON 을 만들고 `deckc` 에 넘겨 쓴다.

### 코딩 에이전트와 함께

Claude Code 나 Codex 같은 에이전트는 스키마를 읽고 덱을 쓴 뒤, `deckc lint --json` 과 `deckc preview` 결과로 배치 오류를 스스로 고칠 수 있다.

1. `deckc schema` 로 입력 스키마를 읽는다.
2. 내장 Pretendard 나 로컬 `.ttf`·`.otf` 글꼴 파일로 덱 JSON 을 쓴다.
3. `deckc lint --json deck.json` 을 돌린다. 결과의 `element`, `path`, `details` 필드를 보고 종료 코드가 0 이 될 때까지 오류를 고친다.
4. `deckc preview deck.json --out-dir png` 로 PNG 를 뽑아 여백과 배치를 눈으로 본다.
5. `deckc build deck.json --out deck.pptx` 로 편집할 수 있는 `.pptx` 를 쓴다.

[에이전트 스킬](#에이전트-스킬)에 이 순서가 들어 있다. 스킬 없이 에이전트에 바로 넘길 수 있는 지시문 예시:

```text
내장 Pretendard 글꼴로 <주제>에 대한 5장짜리 덱을 deck.json 으로 만들어 주세요.
먼저 `deckc schema` 를 실행해 스키마를 확인하고 그대로 따라 주세요.
`deckc lint --json deck.json` 을 돌려 종료 코드가 0 이 될 때까지 모든 오류를 고쳐 주세요.
`deckc preview deck.json --out-dir png` 로 PNG 를 만들고 각 슬라이드의 간격과 배치를 확인해 주세요.
문제가 없으면 `deckc build deck.json --out deck.pptx` 로 최종 파일을 만들어 주세요.
```

### 스크립트와 CI 에서

데이터베이스, API, CSV 에서 뽑은 값으로 JSON 을 만들고 stdin(`-`) 파이프로 `deckc` 에 바로 넘길 수 있다. stdin 으로 읽을 때 글꼴과 그림 경로는 현재 작업 폴더 기준이다.

```sh
# stdin 으로 바로 빌드. 넘침이나 겹침이 있으면 파일을 쓰지 않고 종료 코드 1 로 끝난다
python3 make_deck.py | deckc build - --out report.pptx

# 파이프에서 린트 JSON 만 먼저 확인
python3 make_deck.py | deckc lint --json -

# JSON 을 파일로 남기고 린트, 프리뷰, 빌드를 차례로 실행
python3 make_deck.py > deck.json
deckc lint --json deck.json > lint.json
deckc preview deck.json --out-dir png
deckc build deck.json --out report.pptx
```

린트 오류가 하나라도 있으면 `deckc build` 는 종료 코드 1 로 끝나고 `.pptx` 를 쓰지 않는다. 데이터가 길어져 글자가 상자를 넘길 때 깨진 덱이 그대로 나가지 않고 CI 작업이나 정기 리포트 배치에서 바로 걸린다. 실행 환경에는 LibreOffice 나 헤드리스 브라우저 없이 `deckc` 바이너리만 있으면 된다(내장 Pretendard 말고 다른 글꼴을 쓰는 덱이면 그 글꼴 파일도). GitHub Actions 에서는:

```yaml
- run: curl -fsSL https://raw.githubusercontent.com/simsimhae91/deckc/main/install.sh | sh
- run: python3 make_deck.py | ~/.local/bin/deckc build - --out report.pptx
```

## 덱 JSON

덱은 쓰는 글꼴을 모두 선언한다. `file` 없이 선언하면 deckc 에 들어 있는 글꼴을 쓴다: `Pretendard` 400 과 700([Pretendard](https://github.com/orioncactus/pretendard) 1.3.9, 영문·한글). 다른 글꼴은 `.ttf`·`.otf` 파일로 준다: `{ "family": "Inter", "weight": 400, "file": "fonts/Inter-Regular.ttf" }`, 경로는 덱 파일 기준. 시스템 글꼴은 찾지 않으므로 같은 덱은 어느 기계에서나 같게 배치된다. 배치와 프리뷰는 이 글꼴로 재고, `.pptx` 에는 글꼴 이름(`family`)이 들어간다. 그래서 PowerPoint 를 여는 기계에도 같은 글꼴이 설치되어 있어야 프리뷰와 같게 보인다. 없으면 PowerPoint 가 다른 글꼴로 바꿔 보여 준다.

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

- 요소: `box`(채우기·테두리·모서리, 자식 배치), `text`(문단·run 별 굵기와 색), `line`, `image`(PNG·JPEG, `fit`), `table`, `chart`(`bar`·`line`, 범례 위치).
- 배치: 슬라이드와 `box` 는 flex(`direction`, `wrap`, `gap`, `justify`, `align`, `grow`, `shrink`, `basis`) 또는 grid(`columns`, `rows`, `column`, `row`)로 자식을 놓는다. `position: "absolute"` 와 `inset` 으로 직접 놓을 수도 있다. 단위는 pt, 기본 슬라이드는 960×540pt.
- 모든 속성과 기본값은 `deckc schema` 가 내는 스키마(`schema/deck.schema.json` 과 같다)에 있다. 예제 덱: `tests/fixtures/showcase.json`(7장), 일부러 넘치게 만든 덱: `tests/fixtures/overflow-ko-en.json`.

## 린트 규칙

| 규칙 | 심각도 | 잡는 것 |
|---|---|---|
| `glyph-missing` | error | 글꼴에 없는 글자 |
| `text-overflow-y` | error | 줄 수 × 줄 높이가 상자 높이를 넘음 |
| `text-overflow-x` | error | 줄 안에 들어가지 않는 단어·글리프 |
| `table-overflow-y` | error | 행 높이 합이 표 상자를 넘음 |
| `chart-plot-too-small`, `chart-value-range`, `chart-label-overflow`, `chart-legend-overflow` | error | 그림 영역이 너무 작음, 축 범위 밖 값, 축·범례 글자가 자리를 넘음 |
| `out-of-bounds` | error | 슬라이드 밖으로 나감 |
| `outside-parent` | error | 그리는 부모 상자 밖으로 나감 |
| `overlap` | error | 그리는 요소끼리 겹침(`allowOverlap: true` 면 뺀다) |
| `text-ink-outside` | warning | 글자 잉크가 상자 밖으로 조금 나감(줄 높이가 좁을 때) |
| `text-tight-line` | warning | 줄 폭이 남는 폭 0.5pt 미만으로 꽉 참 |

```text
error[text-overflow-y] slide 1 ko-body: 3 lines need 57.00pt but the box is 40.00pt tall (17.00pt over)
error[overlap] slide 1 card-a: overlaps "card-b" by 20.00x130.00pt
error[out-of-bounds] slide 1 ko-photo: extends past the slide by 50.00pt (right 50.00pt)
```

`--json` 의 각 진단에는 슬라이드, 요소 id, 덱 JSON 안 위치(JSON Pointer), 요소 틀, 규칙별 숫자(`details`)가 들어 있다.

## 검사와 도구

시험은 글꼴 파일 `Pretendard-Regular.otf`, `Pretendard-Bold.otf`([Pretendard](https://github.com/orioncactus/pretendard)), `NotoSansKR-Regular.ttf`, `NotoSansKR-Bold.ttf`([Noto Sans KR](https://fonts.google.com/noto/specimen/Noto+Sans+KR))가 한 폴더에 있어야 한다: `~/Library/Fonts`, 또는 `DECKC_TEST_FONTS` 가 가리키는 폴더. `tools/fetch-test-fonts.sh <폴더>` 가 그 폴더를 채운다(Pretendard 는 `fonts/` 에서 복사, Noto Sans KR 은 내려받아 SHA-256 으로 확인). CI 도 이것을 쓴다. OOXML 스키마 시험에는 `xmllint` 가 필요하다(Linux 에서는 `apt install libxml2-utils`). `tools/ppt-check.sh` 는 Microsoft PowerPoint, `tools/bench.sh` 는 LibreOffice·Poppler·fontconfig(`brew install fontconfig poppler`)가 더 필요하다.

```sh
cargo test                  # 단위·통합 시험 (macOS 에서는 tests/cli.rs 가 sandbox-exec 로 네트워크·다른 프로그램 실행이 없음도 확인)
tools/ppt-check.sh          # Microsoft PowerPoint 로 .pptx 를 PDF 로 내보내 프리뷰와 잰다 → tools/out/compare.md
tools/bench.sh              # LibreOffice + Poppler 경로와 시간 비교 → bench/RESULTS.md
```

- `tools/ppt-check.sh` 는 PowerPoint.app 을 AppleScript 로 움직이므로 터미널에서 직접 돌린다. 쇼케이스 덱과 `tests/fixtures/ppt-text.json`(글자·표·차트 경우들)을 만들어 줄바꿈, 글자 잉크, 표 선, 그림, 차트 막대·글자, 슬라이드 전체 화소, 색을 잰다. 재는 프로그램은 `tools/compare`(deckc 의 배치 코드를 그대로 가져다 쓰는 별도 프로그램)다. `tools/compare-selftest.sh` 는 일부러 심은 차이를 이 프로그램이 잡는지 본다.
- 시험 그림은 `tools/make-assets.py`, 벤치마크 덱은 `tools/make-bench.py` 가 만든다.
- 벤치마크(30장, Apple M4, 조건은 [bench/RESULTS.md](bench/RESULTS.md)): deckc 는 `.pptx` 와 PNG 30장을 약 1초에, LibreOffice + Poppler 는 같은 덱을 같은 글꼴로 약 30초에 만든다.

## 알려진 한계

- 글꼴은 내장 Pretendard 이거나 TrueType/OpenType 파일이어야 한다. 시스템 글꼴을 이름으로 찾지 않는다. `weight` 는 400(보통)과 700(굵게)만 있고, 두 자리 모두 기울지 않은 글꼴이어야 한다(기울임 글꼴 파일은 `font-weight-mismatch` 입력 오류).
- 글꼴·그림 파일은 적힌 경로 그대로 연다(운영체제가 심볼릭 링크를 따라간다). 오류 메시지와 그림 중복 판정에는 `.`·`..` 를 글자 그대로 정리한 경로를 쓴다. 그래서 `링크/../a.png` 와 `a.png` 가 서로 다른 파일을 가리켜도 정리 결과가 같으면 같은 그림으로 보고, 덱에서 먼저 나온 쪽의 파일을 프리뷰와 `.pptx` 에 함께 쓴다. 읽을 수 있는지는 요소마다 그 요소에 적힌 경로로 따로 본다(`image-unreadable`).
- `position: "absolute"` 인 요소는 grid 안에 있어도 `column`·`row` 를 쓰지 않고, 부모 상자(padding 포함) 기준으로 `inset`·퍼센트 크기를 잡는다.
- 차트는 막대(세로)와 꺾은선만 있다.
- 차트에 내장한 엑셀 시트의 글 칸(`<t>`)에는 앞뒤 공백을 지키려고 `xml:space="preserve"` 를 쓴다(Excel 이 쓰는 방식). ECMA-376 Transitional XSD(sml.xsd)는 이 속성을 적어 두지 않아서, XSD 검사에서는 칸마다 이 오류 하나가 나온다. `tests/pptx.rs` 는 시트를 그대로 검사하고 이 오류 말고 다른 오류가 없는지 본다.
- 글은 왼쪽에서 오른쪽으로 쓰는 가로쓰기만 다룬다. 오른쪽에서 왼쪽으로 쓰는 문자(아랍 문자 등)는 입력 오류다.

## 개발 메모

소스와 시험의 주석이 `spec/tests.md 6`, `chart.md 8.3` 처럼 가리키는 절은 개발 때 쓴 설계 명세의 절이다. 명세 문서는 이 저장소에 넣지 않았다.

## 라이선스

[MIT](LICENSE). 다음은 이 라이선스가 아니다: `fonts/` 의 Pretendard 글꼴(deckc 바이너리에도 들어 있다. SIL Open Font License 1.1, [OFL.txt](fonts/OFL.txt), 릴리스 압축 파일에는 `LICENSE-Pretendard-OFL.txt` 로 들어 있다), `tests/ecma376/` 의 스키마 파일([안내](tests/ecma376/README.md)).
