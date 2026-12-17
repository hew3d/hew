---
question: "Can it open and save SketchUp files?"
order: 4
---

Yes, and for every version of SketchUp, from SketchUp 3 through 2027. Hew opens and saves SketchUp's native `.skp` format directly through a clean-room reader and writer: the files that SketchUp 2021 to 2027 save (the free web app included), and the older ones from SketchUp 3 to 8 and 2013 to 2020, including the SketchUp 2017 files that the last free desktop version wrote and that many models are still in. It also reads COLLADA `.dae` files, which every version of SketchUp can export. Imported geometry is healed and classified into watertight Objects where possible, and non-manifold geometry is flagged rather than silently repaired, so you always know what you're starting from. Model Health lists what isn't solid, and the Make Solid wizard closes what can be closed.

An opened `.skp` saves back as the SketchUp version it came in, so a SketchUp 2023 file stays one. File ▸ Save As and File ▸ Export have one SketchUp (.skp) entry with a Version list, and they write any version from SketchUp 3 to 8 and 2013 to 2027. A file opens in the version you pick and every later one. If that version cannot hold something in the model, Hew leaves it out and lists it in a notice.

A file is read by its contents rather than its version number: a file of a release newer than any Hew knows opens with a warning if it can be read at all, and is refused with its version only when it cannot; opening it in any current SketchUp and saving it again produces a file Hew reads.
