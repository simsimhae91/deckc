"""Writes tests/fixtures/spike-lines.json and tests/fixtures/probe-text.json (spec/tests.md 2).

Usage: python3 -I tools/make-text-fixtures.py

Each file holds text boxes: the input (frame, font, size, line pitch, alignment, runs) and what PowerPoint
did with them, measured from the PowerPoint exports kept with the spike and the spec evidence:
  - spike (30 text boxes, table cells left out): input from .sz/spike/out/measure.json (frames, model
    pitch = the whole-point line pitch PowerPoint used) and the bold boxes of the spike deck (deck.rs);
    PowerPoint words from .sz/spike/out/ppt/spike.xhtml (pdftotext -bbox-layout of PowerPoint's PDF) and ink
    from .sz/spike/out/ppt/slide-{n}.png (2 px/pt).
  - probe (11 boxes of probe.pptx slide 3): input from .sz/spec/evidence/out/probe.json, words from
    .sz/spec/evidence/out/ppt/probe.xhtml page 3, ink from .sz/spec/evidence/out/ppt/p-3.png.

Measurements follow spec/tests.md 6 without using any deckc prediction (the fixture must not depend on the
code it checks):
  - ink pixel: a channel differs from white by more than 64 (both decks have white or near-white
    backgrounds under their text: #FFFFFF and the spike cards' #F9FAFB);
  - a box's area = its frame widened by 4 pt left/right and up/down by font-based bounds of the ink overhang
    (at least 8 pt): the frame U predicted ink + 2 pt of tests.md 6, with the prediction replaced by a
    margin that holds any ink of the box;
    the areas of other boxes (1 pt wider) are left out when counting ink, and a word whose centre is in two
    areas stops the tool;
  - PowerPoint lines: word baseline = box bottom - desc x size (desc = hhea descender / unitsPerEm), words
    whose baselines are within P/2 form a line;
  - per line ink: left/right ends of ink in [baseline - 0.75P - 1, baseline + 0.25P + 1] x the area;
  - whole ink: top/bottom/left/right ends of ink in the area.
"""
import json, os, re, sys, unicodedata

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, os.path.join(ROOT, '.sz/spec/evidence'))
from pnglib import load  # noqa: E402  (evidence PNG reader: 8-bit RGB/RGBA)

DESC = {'Pretendard': 494 / 2048, 'Noto Sans KR': 288 / 1000}
BOLD = {'s1.title', 's2.title', 's3.title', 's4.title', 's5.title', 's6.title', 's1.c1.h', 's1.c2.h', 's1.c3.h', 's4.v5'}
ALIGN = {'l': 'left', 'ctr': 'center', 'r': 'right'}
LN = lambda t: ''.join(c for c in t if unicodedata.category(c)[0] in 'LN')
LNP = lambda t: ''.join(c for c in unicodedata.normalize('NFKC', t) if unicodedata.category(c)[0] in 'LNP')


def unicode_table(b):
    """General category (first letter) and NFKC form of every character of the input, for the Rust test,
    which has no Unicode property tables of its own."""
    chars = set(''.join(r['text'] for r in b['runs']))
    chars |= set(unicodedata.normalize('NFKC', ''.join(chars)))
    out = {}
    for c in sorted(chars):
        e = {'cat': unicodedata.category(c)[0]}
        n = unicodedata.normalize('NFKC', c)
        if n != c:
            e['nfkc'] = n
        out[c] = e
    return out


def pages(path):
    x = open(path, encoding='utf-8').read()
    out = []
    for page in x.split('<page ')[1:]:
        out.append([(*map(float, m.groups()[:4]), unescape(m.group(5))) for m in re.finditer(
            r'<word xMin="([\d.]+)" yMin="([\d.]+)" xMax="([\d.]+)" yMax="([\d.]+)">([^<]*)</word>', page)])
    return out


def unescape(s):
    return s.replace('&lt;', '<').replace('&gt;', '>').replace('&quot;', '"').replace('&apos;', "'").replace('&amp;', '&')


def area(b, pad=0.0):
    # ink can rise above the frame by up to (ascender - 0.75 P) and drop below the last line by up to
    # (descender - 0.25 P); 1.2 x size and 0.35 x size bound the ascender and descender of both fonts
    up = max(8.0, 1.2 * b['size'] - 0.75 * b['line'] + 2)
    down = max(8.0, 0.35 * b['size'] - 0.25 * b['line'] + 2)
    return [b['x'] - 4 - pad, b['y'] - up - pad, b['x'] + b['w'] + 4 + pad, b['y'] + b['h'] + down + pad]


inside = lambda r, x, y: r[0] <= x <= r[2] and r[1] <= y <= r[3]


def measure(boxes, words, img):
    w, h, bpp, rows = img
    s = h / 540

    def ink(px, py):
        r = rows[py]
        return max(255 - r[px * bpp + k] for k in range(3)) > 64

    def ends(b, region):
        others = [area(o, 1) for o in boxes if o is not b]
        x0, y0 = max(0, int(region[0] * s)), max(0, int(region[1] * s))
        x1, y1 = min(w, int(region[2] * s + 0.999)), min(h, int(region[3] * s + 0.999))
        e = None
        for py in range(y0, y1):
            for px in range(x0, x1):
                cx, cy = (px + 0.5) / s, (py + 0.5) / s
                if not ink(px, py) or any(inside(o, cx, cy) for o in others):
                    continue
                e = [px, py, px + 1, py + 1] if e is None else [min(e[0], px), min(e[1], py), max(e[2], px + 1), max(e[3], py + 1)]
        return None if e is None else [v / s for v in e]  # left, top, right, bottom in pt

    owner = {}
    for wd in words:
        cx, cy = (wd[0] + wd[2]) / 2, (wd[1] + wd[3]) / 2
        hit = [b['id'] for b in boxes if inside(area(b), cx, cy)]
        assert len(hit) <= 1, f'word {wd[4]!r} is in two boxes {hit}'
        if hit:
            owner.setdefault(hit[0], []).append(wd)
    for b in boxes:
        P = b['line']
        groups = []
        for wd in sorted(owner.get(b['id'], []), key=lambda wd: (wd[3], wd[0])):
            base = wd[3] - DESC[b['family']] * b['size']
            g = next((g for g in groups if abs(g['baseline'] - base) < P / 2), None)
            if g is None:
                groups.append({'baseline': base, 'words': [wd]})
            else:
                g['words'].append(wd)
        lines = []
        for g in sorted(groups, key=lambda g: g['baseline']):
            ws = sorted(g['words'], key=lambda wd: wd[0])
            bl = g['baseline']
            a = area(b)
            e = ends(b, [a[0], bl - 0.75 * P - 1, a[2], bl + 0.25 * P + 1])
            lines.append({
                'letters': LN(''.join(wd[4] for wd in ws)),
                'baseline': round(bl, 3),
                'words': [{'text': wd[4], 'key': LNP(wd[4]), 'x0': round(wd[0], 3), 'x1': round(wd[2], 3)} for wd in ws],
                'ink': None if e is None else [round(e[0], 3), round(e[2], 3)],
            })
        whole = ends(b, area(b))
        b['unicode'] = unicode_table(b)
        b['ppt'] = {'lines': lines, 'ink': None if whole is None else {'left': whole[0], 'top': whole[1], 'right': whole[2], 'bottom': whole[3]}}
    return boxes


def spike():
    base = os.path.join(ROOT, '.sz/spike/out')
    m = json.load(open(f'{base}/measure.json', encoding='utf-8'))
    words = pages(f'{base}/ppt/spike.xhtml')
    out = []
    for n, sl in enumerate(m['model'], 1):
        boxes = []
        for e in sl:
            if e['kind'] != 'text' or '.tbl.' in e['id']:
                continue
            weight = 700 if e['id'] in BOLD else 400
            boxes.append({'id': e['id'], 'slide': n, 'x': e['x'], 'y': e['y'], 'w': e['w'], 'h': e['h'], 'family': e['family'],
                          'size': e['size'], 'line': e['pitch'], 'align': 'left', 'runs': [{'text': e['text'], 'weight': weight}]})
        out += measure(boxes, words[n - 1], load(f'{base}/ppt/slide-{n}.png'))
    assert len(out) == 30, len(out)
    return out


def probe():
    base = os.path.join(ROOT, '.sz/spec/evidence/out')
    pr = json.load(open(f'{base}/probe.json', encoding='utf-8'))
    boxes = []
    for t in pr['texts']:
        r0 = t['paras'][0]['runs'][0]
        runs = []
        for k, p in enumerate(t['paras']):
            for j, r in enumerate(p['runs']):
                runs.append({'text': ('\n' if k > 0 and j == 0 else '') + r[0], 'weight': 700 if r[3] else 400})
        boxes.append({'id': t['id'], 'slide': 3, 'x': t['x'], 'y': t['y'], 'w': t['w'], 'h': t['h'], 'family': r0[1], 'size': r0[2],
                      'line': t['paras'][0]['line'], 'align': ALIGN[t['paras'][0]['algn']], 'runs': runs})
    out = measure(boxes, pages(f'{base}/ppt/probe.xhtml')[2], load(f'{base}/ppt/p-3.png'))
    assert len(out) == 11, len(out)
    return out


for name, boxes, src in [('spike-lines.json', spike(), '.sz/spike/out'), ('probe-text.json', probe(), '.sz/spec/evidence/out')]:
    doc = {'source': f'PowerPoint export in {src}; made by tools/make-text-fixtures.py', 'boxes': boxes}
    with open(os.path.join(ROOT, 'tests/fixtures', name), 'w', encoding='utf-8') as f:
        json.dump(doc, f, ensure_ascii=False, indent=1)
        f.write('\n')
    print(name, len(boxes), 'boxes,', sum(len(b['ppt']['lines']) for b in boxes), 'lines')
