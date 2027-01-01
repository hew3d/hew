#!/usr/bin/env python3
"""Regenerates the Japanese font fixtures. See README.md.

Usage: python -I make_fixtures.py SOURCE_DIR OUTPUT_DIR
"""
import io
import sys
from pathlib import Path

from fontTools.subset import Options, Subsetter
from fontTools.ttLib import TTCollection, TTFont

PROBE = "日本語の図面 カタカナ ひらがな 、。（）ー"
TEXT = PROBE + " 0123456789・"

# Windows language ID -> family name carried by each collection face.
FAMILIES = {0x0409: "Noto Sans CJK JP", 0x0411: "Hiragino Sans", 0x0809: "Yu Gothic"}


def subset(path):
    """Face 0 (the JP face) of a Noto Sans CJK collection, cut down to TEXT."""
    font = TTFont(path, fontNumber=0, recalcTimestamp=False)
    options = Options()
    options.hinting = False
    options.notdef_outline = True
    options.name_IDs = ["*"]
    options.name_languages = ["*"]
    options.drop_tables += ["DSIG", "BASE", "VORG", "vhea", "vmtx", "VVAR"]
    subsetter = Subsetter(options)
    subsetter.populate(text=TEXT)
    subsetter.subset(font)
    # Reload so that the result can be modified and saved again.
    data = io.BytesIO()
    font.save(data)
    data.seek(0)
    return TTFont(data, recalcTimestamp=False)


def rename_families(font):
    name = font["name"]
    name.names = [r for r in name.names if r.nameID not in (1, 16, 17, 21, 22)]
    for language, family in FAMILIES.items():
        name.setName(family, 1, 3, 1, language)


def main(source, output):
    regular = source / "NotoSansCJK-Regular.ttc"
    bold = source / "NotoSansCJK-Bold.ttc"
    variable = source / "NotoSansCJK-VF.ttc"

    subset(regular).save(output / "noto-sans-jp-cff.otf")
    subset(variable).save(output / "noto-sans-jp-cff2-wght.otf")

    collection = TTCollection()
    for path in (regular, bold):
        font = subset(path)
        rename_families(font)
        collection.fonts.append(font)
    collection.save(output / "noto-sans-jp-cff.ttc")


if __name__ == "__main__":
    main(Path(sys.argv[1]), Path(sys.argv[2]))
