# 벤치마크: deckc 와 LibreOffice + Poppler

이 표는 "같은 일의 서로 다른 구현" 의 비교가 아니라, 각 도구가 같은 덱을 배치해 `.pptx` 파일로 쓰고 슬라이드별 PNG 를 얻는 데 드는 시간의 비교다. LibreOffice 는 deckc 의 JSON IR 을 읽지 못하므로, LibreOffice 경로의 입력은 deckc 의 첫 `build` 결과를 복사한 `bench/in/bench.pptx`(복사는 시간 재기에 넣지 않음)다.

2026-12-09 15:24 · `tools/bench.sh` · 덱 `tests/fixtures/bench.json`(30장, `tools/make-bench.py` 가 쇼케이스 7장을 차례로 되풀이해 만든다)

## 기계와 프로그램

| 항목 | 값 |
|---|---|
| 칩 | Apple M4 |
| 메모리 | 24 GB |
| macOS | 27.2.1 (26B131) |
| deckc | deckc 0.1.0, release 빌드, 실행 파일 9.4 MB |
| rustc | rustc 1.99.1 (58cf8f9c3 2026-10-13) (Homebrew) |
| LibreOffice | LibreOffice 26.8.3.1 082986e0cae7a351ff1aec9515dba3c453aec5c0, 앱 크기 808M |
| Poppler | pdftoppm version 26.02.0 |

## 시간 (초, 벽시계)

뒤 실행 5번의 중앙값·최솟값·최댓값과 첫 실행. 첫 실행은 deckc 는 `cargo build --release` 바로 뒤 첫 호출, LibreOffice 는 새 빈 프로필(`-env:UserInstallation=file://{새 임시 폴더}`)로 한 첫 호출이다. 운영체제 파일 캐시는 비우지 않았다(`purge` 는 관리자 권한이 필요하다). 그래서 첫 실행 값은 "처음 부른 때" 이지 "디스크 캐시가 빈 때" 가 아니다. 뒤 실행 5번은 첫 실행의 프로필을 다시 쓴다.

| 단계 | 중앙값 | 최솟값 | 최댓값 | 첫 실행 | 명령 |
|---|---|---|---|---|---|
| deckc 1. 배치·린트·.pptx 쓰기 | 0.161 | 0.115 | 0.347 | 0.973 | `target/release/deckc build bench/work/bench.json --out bench/out/deckc/bench.pptx` |
| deckc 2. PNG 30장 | 0.827 | 0.724 | 2.518 | 2.758 | `target/release/deckc preview bench/work/bench.json --out-dir bench/out/deckc/png` |
| LibreOffice 1. .pptx 읽고 배치해 다시 쓰기 | 3.004 | 1.783 | 6.819 | 11.134 | `soffice --headless -env:UserInstallation=file:///Volumes/DEV-SSD/tmp.noindex/deckc-bench-lo.J7xKkH --convert-to pptx --outdir bench/out/lo bench/in/bench.pptx` |
| LibreOffice 2a. .pptx → PDF | 6.806 | 1.728 | 9.199 | 6.668 | `soffice --headless -env:UserInstallation=file:///Volumes/DEV-SSD/tmp.noindex/deckc-bench-lo.J7xKkH --convert-to pdf --outdir bench/out/lo bench/out/lo/bench.pptx` |
| Poppler 2b. PDF → PNG 30장 | 20.744 | 6.324 | 22.060 | 20.363 | `pdftoppm -r 144 -png bench/out/lo/bench.pdf bench/out/lo/png/p` |

| 경로 합계(단계 중앙값의 합) | 초 |
|---|---|
| deckc (1 + 2) | 0.988 |
| LibreOffice + Poppler (1 + 2a + 2b) | 30.554 |
| 비율 | LibreOffice 경로가 deckc 의 30.9배 |

넘침 판정: deckc 는 1 단계의 린트가 한다. LibreOffice 경로에는 없다(LibreOffice 는 넘침을 알려 주지 않는다).

## 외부 의존성

`otool -L target/release/deckc`:

```
target/release/deckc:
	/System/Library/Frameworks/CoreFoundation.framework/Versions/A/CoreFoundation (compatibility version 150.0.0, current version 5027.1.8)
	/usr/lib/libiconv.2.dylib (compatibility version 7.0.0, current version 7.0.0)
	/usr/lib/libSystem.B.dylib (compatibility version 1.0.0, current version 1359.40.3)
```

## 출력 확인

각 명령 뒤에 기대 파일이 있고, 비어 있지 않고, 수정 시각이 그 명령 시작 뒤인지 확인했다(아니면 스크립트가 실패한다).

- deckc: `bench/out/deckc/bench.pptx` 151916 바이트, PNG 30장 (1920×1080)
- LibreOffice: `bench/out/lo/bench.pptx` 149855 바이트, `bench/out/lo/bench.pdf` 325803 바이트, PNG 30장 (1921×1080)

## 읽을 때 주의

- LibreOffice 가 PDF 에 넣은 글꼴: Pretendard-Bold, Pretendard-Regular. 덱과 같은 글꼴로 그렸다(`FONTCONFIG_FILE=/opt/homebrew/etc/fonts/fonts.conf`, 스파이크와 같은 방법. 이 설정이 없으면 이 기계의 LibreOffice 는 한글이 없는 대체 글꼴로 그려 한글이 빠진다). 스크립트는 다른 글꼴이 들어가면 실패한다.
- deckc 경로는 넘침 판정(린트)을 포함하고 LibreOffice 경로는 포함하지 않는다.
- 한 기계에서 잰 값이다. 다른 프로그램이 함께 돌고 있었을 수 있어 최솟값·최댓값을 함께 적었다. 이번 실행의 1분 평균 부하(`sysctl vm.loadavg`, 이 기계의 코어 10개): 시작 35.11, 끝 47.39. 부하가 코어 수보다 크면 두 경로 모두 느려지고 흩어짐이 커진다.
