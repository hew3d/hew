# Japanese font fixtures

Small subsets of Noto Sans CJK JP, under the SIL Open Font License (see
`OFL.txt`). They are test data only and are never shipped.

| File | What it is |
|---|---|
| `noto-sans-jp-cff.otf` | Static CFF (`OTTO`), weight 400 |
| `noto-sans-jp-cff2-wght.otf` | CFF2 with `fvar`, `wght` 100 to 900, default 100 (so OS/2 reports weight 100) |
| `noto-sans-jp-cff.ttc` | Two CFF faces: face 0 weight 400, face 1 weight 700, both upright |

Every face covers `日本語の図面 カタカナ ひらがな 、。（）ー`, the space, the
digits `0123456789` and `・`, plus `.notdef`. `fsType` is 0.

The two faces of the collection are renamed so that each one reports the
families `Noto Sans CJK JP`, `Hiragino Sans` and `Yu Gothic` (Windows
name records for languages 0x0409, 0x0411 and 0x0809). This lets the
per-OS family table find the fixture on any platform. The glyphs are Noto
in all cases. The two single-face files keep their original names.

## Sources

Noto CJK Sans 2.004, from <https://github.com/notofonts/noto-cjk>. Face 0
of each collection is the JP face.

| File | Distribution package | SHA-256 |
|---|---|---|
| `NotoSansCJK-Regular.ttc` | `fonts-noto-cjk` 1:20230817+repack1-3 | `b76b0433203017ca80401b2ee0dd69350349871c4b19d504c34dbdd80541690a` |
| `NotoSansCJK-Bold.ttc` | `fonts-noto-cjk` 1:20230817+repack1-3 | `faa5f3656a78b2e2d450d27fe8382c778bc2b6bb5ea29c986664a6a435056ceb` |
| `NotoSansCJK-VF.ttc` | `google-noto-sans-cjk-vf-fonts` 2.004-12.fc45 | `d3d8256cdec8dbcb3552284bc6b20c734dd60c2ee9df83b5758e34807c4bac32` |

## Regenerating

Put the three source files in one directory. Then, from this directory,
with fontTools 4.69.1 in a throwaway virtual environment outside the
repository (it is not a dependency of the project):

```sh
python3 -m venv /tmp/fonttools-venv
/tmp/fonttools-venv/bin/pip install fonttools==4.69.1
/tmp/fonttools-venv/bin/python -I make_fixtures.py SOURCE_DIR .
```

The output is byte-for-byte reproducible.
