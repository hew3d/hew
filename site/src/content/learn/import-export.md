---
title: "Import and export"
description: "Hew reads and writes SketchUp files, reads COLLADA, glTF, and STL, and writes manifold STL and 3MF for printing, glTF for everything else, USDZ for AR, and true-size SVG line drawings."
order: 19
---

| Format | Import | Export |
|---|---|---|
| `.hew` (native) | ✓ | ✓ |
| glTF / GLB (`.gltf`, `.glb`) | ✓ | ✓ (`.glb`) |
| COLLADA (`.dae`) | ✓ | — |
| SketchUp (`.skp`, every version: SketchUp 3 through 2027) | ✓ | ✓ |
| STL (`.stl`) | ✓ | ✓ |
| 3MF (`.3mf`) | — | ✓ |
| USDZ (`.usdz`) | — | ✓ |
| SVG line drawing (`.svg`) | — | ✓ |
| Pictures (`.png`, `.jpg`) | ✓ (placed as an image) | — |

## Importing

**File ▸ Import…** accepts SketchUp, COLLADA, glTF, and STL files; the format is detected from the file you pick. (To work on a `.skp` file itself, open it with File ▸ Open instead; see [Files, saving, and recovery](/learn/files-and-saving/#sketchup-files).) Imported geometry is rebuilt into real, editable Hew Objects that you can keep modeling, and Hew checks on the way in which ones are solid.

After every import, an **Import Complete** report says what came in. For example: "Imported 66 objects. 27 are solid. The other 39 are panels, sheets, and open shapes, like glass, terrain, and pipes, which SketchUp models often have. They work as they are." It also lists any meshes that had to be skipped and why, and any texture images the file referenced but Hew couldn't find. Nothing is repaired or dropped behind your back.

**OK** closes the report and leaves everything as it came in. **Make Solid…** opens [Make Solid](#making-imported-shapes-solid) on what you imported. Opening a `.skp` with File ▸ Open shows the same report, titled **Open Complete**, and its summary starts with "Opened". If Hew can read only part of a `.skp`, the report says so, and Hew won't save over the original: **Save** asks where to put the document.

### SketchUp (`.skp`)

Hew reads `.skp` files of every SketchUp version, from SketchUp 3 through 2027, directly; no SketchUp installation required. That covers the files today's SketchUp saves, the free web app included, and every older version back to SketchUp 3; many existing models are still SketchUp 2017 files, from the last free desktop version. Hew reads a file by its content, and whatever the version the same model comes across: names, materials, components, tags, guides, and scenes all arrive natively. A SketchUp group becomes a Hew group and a SketchUp component becomes a shared Hew component, nested assemblies keeping their hierarchy and their sharing intact; a group that exists only to wrap a single solid collapses to that solid, since Hew doesn't need a wrapper to isolate geometry the way SketchUp does. Each SketchUp scene becomes a Hew Scene, keeping its camera (a parallel view keeps its zoom, and the camera's target is set on the model so panning and zooming work from where you are looking), the objects and tags it hides, its active section cut, and the axes of its saved style; a cut made outside any scene comes across as Hew's section plane too. Glass and other transparent materials stay see-through, a face painted differently on each side keeps both paints, and parts a component hides stay hidden in every copy of it. SketchUp locks each copy on its own while Hew locks the shape, so a locked group comes across locked, and a component comes across locked in every copy when any one copy of it was locked; when only some of its copies were, a line in the import report's details says so. A save writes a locked shape's lock on every copy. SketchUp 3 and 4 can't store locks and no SketchUp can lock a placed image, so saving those leaves them unlocked, and the save says so. SketchUp's dimensions and leader texts arrive as Hew dimensions and text on their tags, so they show and hide with them, inside groups and components too; only screen texts, which SketchUp pins to the view rather than the model, aren't read, and a save back keeps them in the file as they are. Lines that bound no face come across as drafting lines: a group of lines, like a section outline or a construction sketch, becomes a group holding its drawing, which shows and hides with the group, and a component of lines alone, like a wire-frame box or a light rig, becomes a component of its drawing. A closed loop of such lines stays a loop with no face, as it is in SketchUp; draw over one of its lines with the Line tool to give it a face. Guides come across on their layers' tags, so they show and hide with the tags the way SketchUp shows them scene by scene, and a guide that starts at a point or runs between two keeps its length. Guides inside a hidden group or component stay in the file but aren't shown, and unhiding it in Hew doesn't bring them up until you save and reopen the file. Hidden lines are left out, since Hew has no hidden drawing, and a save back keeps them. Photos placed as images come across, inside groups and components too. Importing into an empty document also adopts the view the file was saved with, so the model first appears the way it last did in SketchUp, including whether the axes show. The file's background, sky, and ground colors are not used, because SketchUp is always light and those colors look wrong in Hew's dark theme; Hew keeps them in the file, so a save back to `.skp` writes them unchanged. Importing into a document that already has content leaves your view alone. (The reader is [Skpwright](https://github.com/hew3d/skpwright), a clean-room implementation with no Trimble SDK code in its lineage.) If a file has damaged sections, the importer recovers what it can and lists warnings in the import report. A part with a face that isn't flat is left out and listed under **Parts left out** in the report; a model drawn very far from the origin can lose parts this way. A file that was cut short, by a download or copy that didn't finish, is refused when nothing of it can be read; when some of it can, it opens with a notice that parts of the model may be missing. Either way, a fresh copy of the file is the fix. A file of a release newer than any Hew knows is read as far as it can be, with a warning; if nothing of it can be read it is refused with its version, and opening it in any current SketchUp and saving it again produces a file Hew reads.

### COLLADA (`.dae`)

COLLADA import covers SketchUp's own export path, including a healing pass that repairs the specific non-manifold artifacts SketchUp's exporter is known to produce. COLLADA stores textures as separate image files: the desktop app scans the folders next to the file automatically, and the web app lets you point at the folder containing the images.

### glTF / GLB

Both `.gltf` and `.glb` import, with embedded textures and the full node hierarchy.

### STL

STL is where downloaded prints live — Printables, Thingiverse, anywhere makers share models — and Hew reads both the binary and text (ASCII) flavors, auto-detected from the file itself. STL is the crudest format Hew imports: no object grouping, no names, no materials, no units, and its per-triangle normals are unreliable enough that Hew ignores them and works out which way is "outward" from the geometry itself, the same way every other importer does.

Because STL carries no unit information at all, Hew asks once per import: millimeters (the default — the near-universal maker convention), centimeters, inches, or meters. Picking wrong is the single most common STL headache ("why is my model 1000× too big"), so there's no silent guess. Your last choice is remembered for the rest of the session.

A single-part file becomes one Object. A multi-part plate — several disconnected shapes saved into one `.stl`, common for a print batch — comes back as one Object per part, each independently assessed for watertightness. Objects are named from the file: `bunny.stl` gives you "bunny", or "bunny", "bunny (2)", "bunny (3)" for a multi-part file. A part with a gap in it imports anyway as an open shape, exactly like a COLLADA or glTF mesh with a gap: never refused, never patched shut behind your back.

A hollow model — one whose outer wall encloses a separate inner wall (vase-mode or explicit wall-thickness prints) — reconstructs into one watertight Object with the inner wall as a cavity, a real void in the material, exactly how a hollow is meant to be. A solid piece floating inside that cavity comes in as its own separate Object.

### Pictures (`.png`, `.jpg`)

To trace over a floor plan, a photo of a wall, or a sketch, place it in the model as a picture: **File ▸ Import Image…**, or drop a PNG or JPEG onto the view. Unlike File ▸ Import…, this adds to the model you have open.

The picture follows the cursor, 1 m wide, on the face under it or on the ground. Click where one corner goes, then move to size it: it keeps its proportions, and it grows toward whichever side of that corner you move to. Click again to place it, or type the width: the picture takes that width at once, and Enter or a click places it. Esc after the first click starts over; Esc before it cancels. To place a picture on a plane of its own, press an arrow key before the first click, the same way you lock a plane for the drawing tools: right for red, left for green, up for blue. With a plane locked, the first Esc unlocks it and leaves the picture ready to place; the next Esc cancels.

A placed picture is a component named after the file, holding one face painted with the picture, the way a SketchUp image arrives. It stands upright on a wall and faces you. Placing it is one undo step, and it is selected afterward. To size it to a known length, double-click it to open it, measure an edge whose real length you know with the Tape Measure, type that length, and choose to resize: the picture stays stretched over the face. Hew keeps the picture file exactly as it is, so a large photo makes a large model file; pictures over 64 megapixels are refused, so save a smaller copy first. A picture can also be placed too small or too big: each side has to be at least 0.001 mm and at most 1,000,000 m, and Hew tells you which when you drag or type a size outside that.
### Combining with large imports

A union, subtract, or intersect against a big imported mesh (hundreds of thousands of triangles) works, but it can take a while on the biggest ones. If it says a face "isn't flat enough to combine," that object has a warped face from the source file; nothing is guessed or patched, and the object stays as it was.

## Making imported shapes solid

Everything you model in Hew is solid. An imported model usually isn't, all the way through, and that's fine: SketchUp lets you draw glass as one face, a duct as an open pipe, and a box without its lid. Those work in Hew as they are. You need a solid only to push or pull it, combine it with another, slice it, or 3D print it, and **Make Solid** closes what can be closed.

Open it with **Object ▸ Make Solid…** (or the command palette), or with **Make Solid…** in the import report. With something selected it works on the selection; otherwise on the whole model. The window opens beside the model, so you can still orbit and zoom; drag its left edge to make it wider.

The first page sums up what Hew found and what it recommends. **Use recommended choices** does that in one step. **Go step by step** shows one kind of shape per page:

- **Openings.** Shapes with open sides or gaps. Most are open on purpose, like a duct or a box without a lid, so on the whole model Hew leaves them open; choose **Close the openings** to add a flat face across each one. On a selection, closing is the recommended choice, since you picked those shapes to make them solid.
- **Rejoin split shapes.** SketchUp drew each of these as one shape with a wall inside it, and they came in as separate pieces. Hew closes the pieces where they meet and removes the wall between them, or keeps the wall if you choose. Openings the shape was drawn with stay open. The choices are radio buttons: **Rejoin the pieces and remove the inside walls** (the recommended one) closes the pieces and removes the wall, but leaves them as separate objects. **Rejoin the pieces and keep the inside walls** closes the pieces and leaves the walls where they are. **Rejoin as one solid** also joins the pieces into a single object, which keeps the name of the largest piece. Use it when the shape was meant to be one thing. In Model Health, each split shape has a **Rejoin** button with a **Keep the inside walls** checkbox, and a **Rejoin as one solid** button beside them. Rejoin as one solid does not work on a shape drawn with an opening, and Hew can't rejoin pieces inside a group in a component yet; use Rejoin for those.
- **Flat panels.** Single flat faces such as glass, signs, or a drawn floor. Hew leaves them as they are; choose **Add thickness** to make them solid (in front, behind, or centered).
- **Curved sheets.** Single curved faces such as terrain or fabric. Hew can't add thickness to curved sheets yet.
- **Can't be closed.** Shapes whose open edges don't lie flat, or branch, so no flat face can close them. These are usually open on purpose too: a pipe fitting with three open ends, an electrical box with an open front.

**Choose for each item** under a list gives every item its own checkbox, so you can close one duct and leave the rest open.

Click any item in a list to see it: Hew hides everything else, frames it, and draws its open edges, and if the item is part of a group or component, the rest of that group or component stays visible but faded. For a shape that can't be closed, a sentence under the list says why. **Show everything** at the top of the view, or Escape, brings the rest back.

The last page lists what will happen; **Make Solid** does it as one step, so **Edit ▸ Undo** puts everything back. Anything Hew couldn't close is listed afterward with the reason.

To work through objects one at a time instead, choose **Object ▸ Model Health…**. It opens a window over the view that lists every object that isn't solid, grouped the same way, with **Close**, **Add thickness…**, and **Keep as is** (which hides it from the list) on each one. Drag the window by its title to move it out of the way, or by its bottom-right corner to resize it; Hew opens it there next time. When it frames an object, the object lands in the part of the view the window doesn't cover. Object Info has the same buttons for the selected object. Pushing or pulling a flat panel with the [Push/Pull](/learn/push-pull/) tool also turns it into a solid. Scripts can do the same through the Hew API; see [the API guide](https://github.com/hew3d/hew/blob/main/docs/API_GUIDE.md).

## Making drawn shapes solid

Shapes you draw yourself become solids on their own when their faces close a space (see [Faces and solids from lines](/learn/drawing/#faces-and-solids-from-lines)). **Object ▸ Make Solid…** also works on drawing. Select the shapes (the faces of a half-built box, say) and choose it. Hew first fills any faces the selected lines can close, then looks for a space they enclose, and if it finds one, makes it a solid, all as one step called "Make Solid". If the shapes touch a solid's face and close against it, that solid grows. This is also the way to close drawing that was made before faces closed automatically, or a shape whose last edit wasn't drawing, such as a move.

If the shapes don't close, nothing changes. Hew draws the gaps in the view instead: open edges in red, and loops of lines that don't lie on one plane in the warning color. The window says how many edges are open, for example "Not closed yet. 6 open edges are marked in red." Draw the missing faces or lines and run it again, or let the automatic rule do it when the last one lands. Three Rectangles meeting at a corner, a floor and two walls, show six open edges. When the open edges form a loop that doesn't lie flat, the window adds that a single face can't close them and suggests trying a line across the opening to split it into flat faces.

Scripts can do the same with `hew.solid.from_faces`; see [the API guide](https://github.com/hew3d/hew/blob/main/docs/API_GUIDE.md).

## Mending imported meshes

Meshes from scans, STL files, and some exporters are often *almost* closed: points that should be one point sit a hair apart, two parts touch at a single point, there's a small hole, or a sliver of face has no real width. Make Solid can't close these, because its flat faces need clean open edges to land on. **Mend** repairs the mesh itself.

Open **Object ▸ Model Health…**. An object Mend can work on has a **Mend** button, and the heading over the list has **Mend all**. Mend does these things, each of which you can switch off:

- **Merge nearby points.** Points closer together than a distance become one. The distance starts at a value Hew picks for the object; type another in the **Closer than** box to change it. If the number is out of range, the box tells you the range.
- **Separate parts that touch at a point.** A shape pinched at one point is split into the separate parts it really is.
- **Fill small gaps.** Holes in the surface are filled with flat or curved patches.
- **Remove paper-thin overlaps.** Faces with no real width, folded on top of each other, are taken out so the surface can close along the seam.

Choose **Choose what to mend** under the button to tick or untick steps. Before you commit, a line reads what Mend will do, such as "Mend will merge 312 nearby points, separate 2 spots where parts touch at a single point and fill 7 small gaps (3 flat, 4 curved)." If some gaps are too big or too tangled to fill, the line adds how many: "1 gap will stay open." Hover the Mend button and the model shows the points it would merge in red, the points it would separate in blue, and the holes it would fill in green. If there's nothing to do with the steps you ticked, the line says so: "Nothing to mend here."

Mend never runs on its own. Click it and the work happens as one undo step, so **Edit ▸ Undo** puts the object back exactly. **Mend all** does every object in the list in one step, using each object's own merge distance unless you typed one. Mend does what it can. A gap that would cut through other faces, or is too tangled to fill, stays open: afterward Mend lists each gap that stayed open with the reason ("Filling this gap would cut through other faces, so it was left open."), and the preview tells you beforehand how many gaps will stay open. One **Undo** takes the whole Mend back. If merging that far would fold faces onto each other, Hew tells you to turn on separating parts that touch at a point too.

Objects that need this are listed under **Needs mending**, in the panel and in the Make Solid wizard, where the choice is **Mend what can be mended** or **Leave them as they are**.

## Exporting

**File ▸ Export…** shows the system save dialog with a **Format** list in it; a format with options of its own (STL's curve resolution, SVG's view and scale, SketchUp's version) shows them under the list while it's the one chosen. The next export starts on the format you used last. In the browser, whose save dialog has no format list, Hew shows its own Export dialog first, with the same formats and options:

![The browser's Export dialog with STL selected, showing the format and curve-resolution selectors](/docs/export-dialog.webp)

### SketchUp (`.skp`)

Hew writes every SketchUp version, from SketchUp 3 through 2027. The format list has one **SketchUp (.skp)** entry, and choosing it shows a **Version** list: SketchUp 2027 down to SketchUp 2013, then SketchUp 8 down to SketchUp 3. A file opens in the version you pick and every later one. The list starts on the version of the file you opened, or on SketchUp 2027 when the document did not come from a `.skp`, and after an export it starts on the version you exported last. Export writes a copy and leaves the document where it is; to keep working in a `.skp` file, use Save As instead. Names, materials, textures, tags, guides, groups, components, and scenes are written. Where a SketchUp file cannot hold something exactly, Hew writes the closest equivalent, and where the version you picked cannot hold something at all, Hew leaves it out. A notice lists both, for example curved surfaces written as smooth facets, or "SketchUp 2022 does not hold physically based materials; 1 left out". Unlike the notice for a Save, it appears on every export.

### STL — for 3D printing

Binary STL, in **millimeters**, Z-up, ready for any slicer. Hew models are watertight solids, so the exported STL is manifold: no repair step, no "fix errors?" prompt in your slicer.

STL has a **Curve resolution** option. Because drawn circles and arcs remember their exact geometry, Hew can rebuild curved walls at export time at any smoothness — the facets you modeled with are the floor, not the ceiling. "As modeled" writes the stored facets verbatim; Draft through Ultra re-facet every eligible curved wall at 24 to 192 segments per turn, and the mesh stays manifold at every setting. A curved wall that later operations have made irregular (a boss on the wall, a boolean seam through it) keeps its stored facets rather than being approximated.

The export is **gated on solidity**. If any object isn't solid, Hew shows *Export STL Anyway?* with those objects listed by name. **Make Solid…** there opens Make Solid on just those objects; **Export Anyway** exports them as they are. STL contains geometry only (no names, colors, or units metadata) and merges everything into one mesh.

### 3MF — for multi-part printing

3MF is the modern print format: **explicit millimeter units**, Z-up, and — unlike STL — real structure. Every object and component instance exports as its own named part with its face colors, so a multi-part print arrives in your slicer as separate, recognizable pieces instead of one anonymous blob. The same solidity gate as STL applies.

### glTF (GLB) — for everything else

A single `.glb` file in the industry-standard format: **meters, Y-up**, with your object hierarchy, per-instance transforms, names, colors, and embedded textures. Use it for Blender, game engines, web viewers, or any modern 3D pipeline; the round trip through Blender is tested for fidelity. Only solid geometry exports; sketches and guides stay home.

### USDZ — for AR Quick Look and USD pipelines

A single `.usdz` file — **meters, Y-up**, one named part per object or component instance, with face colors carried over as materials. This is the format iOS understands natively: AirDrop it, attach it to a Message, or open it from Files, and it launches straight into AR Quick Look, dropped into the room in front of you at true scale, no app required. It also opens in any USD-aware tool (Pixar's usdview, Blender's USD importer, Apple's Reality Composer). Textured materials export as their tint color rather than the image itself.

On an iPhone or iPad, [Shop Mode](/learn/hew-on-your-phone/#view-in-ar-ios-only) skips this dialog entirely — a **View in AR** button exports and launches Quick Look directly from the model open in your hand.

### SVG line drawing — for laser, CNC, and vector tools

A true-size hidden-line drawing of the model, written as an `.svg` with a millimeter `viewBox` so laser cutters, CNC software, and any other vector tool reads it at its real dimensions. Choose a **View** (Current or one of the seven standard views), a **Scale** (1:1 by default — the ladder is the same one [Printing](/learn/printing/#scaled) uses), whether **Hidden lines** draw dashed, and whether **Dimensions & text** are included. Hidden surfaces are removed by the same engine that draws vector Line art on a printed page — see [Printing](/learn/printing/) for paper and PDF output of the same drawing.

### What about STEP?

Hew doesn't import or export STEP/IGES. For those jobs: STL or 3MF to print, glTF to interchange, USDZ for AR, `.hew` or `.skp` to keep working.
