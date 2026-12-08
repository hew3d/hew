#!/usr/bin/env python3
"""Generate crates/pdfwrite/tests/fixtures/shape/*.tsv with HarfBuzz.

Oracle for the embedded-font text layout of docs/design/pdf-fonts.md
(decisions 6, 7, 12). Re-run only when the bundled fonts or the string list
change; the committed .tsv files are the test input, so cargo tests never
need hb-shape, fribidi or node.

    python3 crates/pdfwrite/tests/gen_shape_fixtures.py

Needs on PATH: hb-shape (HarfBuzz), fribidi, node (only for the two dates).
Run it from anywhere; paths are relative to this file.

Method, per source string and per weight (Regular, Bold):
  1. Step of each character (decision 6): Arabic-script characters use the
     `arabic` face; Latin, Greek and Cyrillic use `sans`; Common and
     Inherited characters, including those inside the Arabic blocks (see
     ARABIC_BLOCK_NOT_ARABIC), take the context face (decision 7: nearest earlier
     character with a face, else nearest later, else sans) if that face has
     the glyph, else `sans` if it has the glyph, else `symbol` if Hew's
     Symbol table encodes it, else `dingbats` likewise, else `sans` glyph 0.
     Default-ignorable characters take part in bidi and draw nothing.
  2. Embedding levels from `fribidi --ltr --levels` (base level forced to
     left to right, decision 12).
  3. Pieces are maximal runs of one level and one step; they are reordered
     into visual order (rule L2 over pieces).
  4. Each piece is shaped alone by `hb-shape` in its run direction (odd
     level = rtl). `arabic` pieces pass --script=Arab --language=ar; `sans`
     pieces let HarfBuzz guess the script. Default features.

Columns (tab separated; one row per piece, rows of one source string are
consecutive and in visual order, left to right):
  text      the piece's logical text, with `\\t`, `\\n`, `\\\\` escaped
  face      sans | arabic | symbol | dingbats
  weight    regular | bold
  direction ltr | rtl
  gids      comma separated glyph ids in visual order; `-` for symbol and
            dingbats pieces (unshaped single-byte runs)
  advances  comma separated x advances in font units (units per em 1000)
  xoff      comma separated x offsets
  yoff      comma separated y offsets
  clusters  comma separated cluster values: character indices into `text`
            (hb-shape's default, not UTF-8 byte offsets)
  source    the whole source string the piece came from
  piece     the piece's index in visual order within the source string
"""
import json, os, re, subprocess, sys, unicodedata

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.abspath(os.path.join(HERE, "..", "..", ".."))
FONTS = os.path.join(ROOT, "app", "src", "assets", "pdf-fonts")
OUT = os.path.join(HERE, "fixtures", "shape")
FONT_FILES = {
    ("sans", "regular"): f"{FONTS}/noto-sans/NotoSans-Regular.ttf",
    ("sans", "bold"): f"{FONTS}/noto-sans/NotoSans-Bold.ttf",
    ("arabic", "regular"): f"{FONTS}/noto-sans-arabic/NotoSansArabic-Regular.ttf",
    ("arabic", "bold"): f"{FONTS}/noto-sans-arabic/NotoSansArabic-Bold.ttf",
}
# pdfwrite's symbol_glyph / dingbat_glyph tables.
SYMBOL = set("←↑→↓′″≈≤≥")
DINGBATS = set("✂✁✃✄")
IGNORABLE = {0x200E, 0x200F, 0x061C, 0x200B, 0x200C, 0x200D, 0xFEFF}
ARABIC_RANGES = [(0x0600, 0x06FF), (0x0750, 0x077F), (0x08A0, 0x08FF),
                 (0xFB50, 0xFDFF), (0xFE70, 0xFEFF)]
# Code points inside ARABIC_RANGES whose Unicode Script is not Arabic
# (Scripts.txt, Unicode 16): Common punctuation and tatweel, and the
# Inherited harakat and marks. They resolve from context like any other
# Common or Inherited character.
ARABIC_BLOCK_NOT_ARABIC = [
    (0x0605, 0x0605), (0x060C, 0x060C), (0x061B, 0x061B), (0x061F, 0x061F),
    (0x0640, 0x0640), (0x06DD, 0x06DD), (0x08E2, 0x08E2), (0xFD3E, 0xFD3F),
    (0xFEFF, 0xFEFF), (0x064B, 0x0655), (0x0670, 0x0670),
]

def hb(face, weight, text, direction):
    cmd = ["hb-shape", "--font-file=" + FONT_FILES[(face, weight)],
           "--output-format=json", "--no-glyph-names",
           "--direction=" + direction]
    if face == "arabic":
        cmd += ["--script=Arab", "--language=ar"]
    cmd += ["--text=" + text]
    return json.loads(subprocess.check_output(cmd))

_cov = {}
def covered(face, ch):
    k = (face, ch)
    if k not in _cov:
        _cov[k] = hb(face, "regular", ch, "ltr")[0]["g"] != 0
    return _cov[k]

def own_face(cp):
    if any(a <= cp <= b for a, b in ARABIC_RANGES):
        if any(a <= cp <= b for a, b in ARABIC_BLOCK_NOT_ARABIC):
            return None  # Common or Inherited: resolved from context
        return "arabic"
    ch = chr(cp)
    name = unicodedata.name(ch, "")
    if name.startswith(("LATIN", "GREEK", "CYRILLIC")):
        return "sans"
    return None  # Common, Inherited or another script

def steps(text):
    cps = [ord(c) for c in text]
    own = [own_face(cp) for cp in cps]
    out = []
    for i, cp in enumerate(cps):
        ch = chr(cp)
        if cp in IGNORABLE:
            out.append("ignored"); continue
        if own[i]:
            out.append(own[i]); continue
        ctx = next((own[j] for j in range(i - 1, -1, -1) if own[j]), None) \
            or next((own[j] for j in range(i + 1, len(cps)) if own[j]), None) \
            or "sans"
        if covered(ctx, ch): out.append(ctx)
        elif covered("sans", ch): out.append("sans")
        elif ch in SYMBOL: out.append("symbol")
        elif ch in DINGBATS: out.append("dingbats")
        else: out.append("sans")  # uncovered: glyph 0 of sans
    return out

def levels(text):
    r = subprocess.run(["fribidi", "--ltr", "--levels", "--novisual"],
                       input=text + "\n", capture_output=True, text=True, check=True)
    lv = [int(x) for x in r.stdout.split()]
    assert len(lv) == len(text), (text, lv)
    return lv

def esc(s):
    return s.replace("\\", "\\\\").replace("\t", "\\t").replace("\n", "\\n")

def rows_for(source, weight):
    st, lv = steps(source), levels(source)
    pieces = []  # [level, step, text]
    for ch, s, l in zip(source, st, lv):
        if s == "ignored":
            # takes part in bidi (level already computed) but draws nothing
            continue
        if pieces and pieces[-1][0] == l and pieces[-1][1] == s:
            pieces[-1][2] += ch
        else:
            pieces.append([l, s, ch])
    # L2 over pieces: reverse runs at each level from highest down to lowest odd
    order = list(range(len(pieces)))
    if pieces:
        top = max(p[0] for p in pieces)
        low = min((p[0] for p in pieces if p[0] % 2 == 1), default=None)
        if low is not None:
            for lvl in range(top, low - 1, -1):
                i = 0
                while i < len(order):
                    if pieces[order[i]][0] >= lvl:
                        j = i
                        while j < len(order) and pieces[order[j]][0] >= lvl:
                            j += 1
                        order[i:j] = reversed(order[i:j])
                        i = j
                    else:
                        i += 1
    rows = []
    for n, k in enumerate(order):
        level, face, text = pieces[k]
        d = "rtl" if level % 2 else "ltr"
        if face in ("symbol", "dingbats"):
            g = a = x = y = c = "-"
        else:
            sh = hb(face, weight, text, d)
            g = ",".join(str(e["g"]) for e in sh)
            a = ",".join(str(e["ax"]) for e in sh)
            x = ",".join(str(e["dx"]) for e in sh)
            y = ",".join(str(e["dy"]) for e in sh)
            c = ",".join(str(e["cl"]) for e in sh)
        rows.append([esc(text), face, weight, d, g, a, x, y, c, esc(source), str(n)])
    return rows

HEADER = ["text", "face", "weight", "direction", "gids", "advances",
          "xoff", "yoff", "clusters", "source", "piece"]

def write(name, sources):
    with open(os.path.join(OUT, name + ".tsv"), "w", encoding="utf-8", newline="\n") as f:
        f.write("\t".join(HEADER) + "\n")
        for s in sources:
            for w in ("regular", "bold"):
                for r in rows_for(s, w):
                    f.write("\t".join(r) + "\n")

def po_print_strings(lang):
    path = os.path.join(ROOT, "app", "src", "locales", lang, "messages.po")
    out, seen = [], set()
    for block in open(path, encoding="utf-8").read().split("\n\n"):
        if "#: src/print/" not in block and not re.search(r"^#: .*src/print/", block, re.M):
            continue
        if "msgid_plural" in block:
            continue
        m = re.search(r'^msgstr ((?:".*"\n?)+)', block + "\n", re.M)
        if not m:
            continue
        s = "".join(json.loads(l) for l in m.group(1).strip().split("\n"))
        if s and s not in seen:
            seen.add(s); out.append(s)
    return out

def node_date(lang):
    js = ("process.stdout.write(new Date(Date.UTC(2026,11,6,12)).toLocaleDateString("
          f"'{lang}',{{year:'numeric',month:'short',day:'numeric',timeZone:'UTC'}}))")
    return subprocess.check_output(["node", "-e", js], text=True)

def main():
    os.makedirs(OUT, exist_ok=True)
    write("latin", ["AVATAR To Wa fi ffi 12:30 Müller Zażółć ⅜ ½ İstanbul Ελληνικά Привет"])
    write("arabic", ["قائمة القطع",
                     "لا يُمكِنُ الله",  # lam-alef, shadda/damma marks, Allah ligature
                     "صفحة 3 من 5",
                     "صفحة 3 من 5 · بلاطة B3"])
    write("builtin", ["→ B4", "✂ trim"])
    write("marks", ["\u064e\u0651 قائمة", "\u0651"])  # starts with a mark
    write("dates", [node_date("ar"), node_date("ar-EG"), node_date("de")])
    write("catalog_ar", po_print_strings("ar"))
    write("catalog_de", po_print_strings("de"))

if __name__ == "__main__":
    sys.exit(main())
