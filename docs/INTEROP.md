# Hew — Import and export

Hew's native format, `.hew`, is a documented, open zip container — see
`docs/dev/HEW_FILE_FORMAT.md`. Save and load through it with no round-trip
loss. Everything else — COLLADA, SketchUp, glTF, STL, 3MF — is interop:
bring outside geometry in, or send Hew models out to other tools. SketchUp
`.skp` is both: it opens and saves as a document format, and exports as a copy.

## Format matrix

| Format | Direction | Status | Notes |
|---|---|---|---|
| `.hew` (native) | save / load | Supported | Zip container, JSON manifest, binary geometry buffers. Lossless round-trip; the only format that preserves components/instances, tags, guides, and document metadata. |
| COLLADA `.dae` | Import | Supported | SketchUp's own COLLADA export, and any COLLADA 1.4 source. Geometry, materials/textures, node hierarchy, and component instancing all map through. |
| SketchUp `.skp` | Import / open | Supported | Direct read via Skpwright (see below) of every SketchUp version, 3 through 2027 (3 to 8, then 2013 to 2027), the free web app's files included. A file is read by its content, whatever its version. Names, materials, textures, tags (from layers), guides, scenes, and component instancing carry over. File ▸ Open makes the file the document's own; File ▸ Import… adds it to the current document. |
| SketchUp `.skp` | Save / Save As / Export | Supported | Writes every SketchUp version, 3 through 2027, each as that version's own file: a file opens in the SketchUp version it was written for and in every later one. Save writes a file back in the version it was opened in, so a SketchUp 2023 file stays a SketchUp 2023 file. Save As and Export have one **SketchUp (.skp)** entry with a **Version** list under it, SketchUp 2027 down to 2013 and then 8 down to 3, preselected to the file's own version; a document that did not come from a `.skp` starts at SketchUp 2027. On the API the formats are `skp2013` to `skp2027` and `skp3` to `skp8`; bare `skp` writes SketchUp 2026's file, or SketchUp 2027's when the model holds something only 2027 saves. Every version can always be chosen, and a version leaves out what it cannot hold. SketchUp 2026 and older leave out hatch patterns, environments, snaps, procedures, layer page behaviors, occlusion maps and the coordinate reference system. SketchUp 2025 and older also leave out some attributes of physically based materials, and SketchUp 2024 and older leave out their metallic, roughness, normal and occlusion data altogether (the material, its color and its texture stay). SketchUp 2021 and older take nested tags as flat layers named by their path, and SketchUp 2021 leaves out a scene's own transition and delay. SketchUp 3 and 4 carry fewer kinds of content than newer versions (no layer or attribute records, and SketchUp 3 neither hidden state nor radial dimensions). What a SketchUp file cannot hold exactly, and what the chosen version leaves out (one entry per kind of content, for the document's own content and for what the opened file carried), is reported as a short list in the app (a one-time notice per document for Save, every time for Save As and Export); nothing is reported when nothing is lost. |
| glTF / GLB | Import | Supported | `.gltf` and `.glb`, including Hew's own export output. Geometry, materials, and embedded textures round-trip, and a material's metallic and roughness factors are read; see known gaps below. |
| glTF / GLB | Export | Supported | Binary `.glb`, written by the shared kernel-side writer in `mesh-export`. Y-up, meters. Materials carry color, embedded texture, opacity, and metallic and roughness factors; see [Metallic, roughness and opacity](#metallic-roughness-and-opacity-in-glb-usdz-and-gltf). |
| STL | Export | Supported | Binary STL, Z-up, millimeters (the slicer convention). Export is gated on the model being watertight — a non-solid Object is flagged before writing. |
| STL | Import | Supported | Binary and ASCII, auto-detected (`stl-import`). STL carries no units, so the app asks for the source unit on import. |
| PNG / JPEG picture | Import (place) | Supported | File ▸ Import Image…, a dropped picture, or `hew.doc.import` of a `.png`/`.jpg` (`image-import`): placed as a component holding one face painted with the picture, the shape a `.skp` image arrives in. The bytes are kept verbatim; over 64 megapixels is refused. |
| OBJ | Import / Export | Not implemented | No OBJ path exists in either direction. |
| 3MF | Export | Supported | OPC container with explicit millimeter units, Z-up; one `<object>` per world object / instance member carrying its display name and per-face colors (core-spec `basematerials`). Solid-gated like STL. |
| 3MF | Import | Not implemented | No `.3mf` reader exists yet. |
| USDZ | Export | Supported | Uncompressed USD zip (`model.usda`), Y-up, meters; one `Mesh` per part with `UsdPreviewSurface` materials that carry color, opacity, metallic and roughness. Validates under the ARKit profile, so it opens directly in AR Quick Look. |
| SVG line drawing | Export | Supported | True-size hidden-line drawing of a view at a chosen scale, millimeter `viewBox`, hidden lines removed or dashed; the same engine (`hlr`) that draws vector Line art on a printed page. Also headless as `hew.view.line_drawing`. |
| PDF | Export (print) | Supported | File ▸ Print… ▸ Save PDF…: the composed print pages (Standard or Scaled, tiled), written by `pdfwrite` — vector Line art stays vector; also headless as `hew.print.pdf`. A document with text beyond Western European embeds subset Noto Sans (Noto Sans Arabic for Arabic), and its Latin, Greek, Cyrillic and Arabic text can be selected and searched; a document with only Western European text is written in Helvetica with no embedded font. The desktop app and `hew-cli` draw Japanese text from a Japanese font installed on the machine (Hiragino Sans on macOS, Yu Gothic on Windows, Noto Sans CJK JP on Linux, each with fallbacks), and that text can be selected and searched too; Chinese text uses the same font and takes Japanese character forms. The app draws text no font covers (Hebrew, Korean, Thai, some symbols, all Japanese in the web app, and Japanese on a desktop with no usable Japanese font) as an image that matches the preview and cannot be selected. Headless, text no font covers prints as empty boxes and `hew.print.pdf` names it in `warnings`. |
| STEP / IGES | Import / Export | Planned, not started | Planned as a C++ sidecar using OpenCASCADE, invoked from the desktop shell and converting through the native format. A full B-rep converter is a heavyweight piece of work and is not on the near-term path. |

## Import pipeline

Every import format funnels through the same shape: **parse → heal → build
Objects**.

1. **Parse.** Each format has its own crate (`dae-import`, `skp-import`,
   `gltf-import`) that reads the source bytes and extracts raw geometry
   (positions, per-face vertex loops, material references), independent of
   Hew's internal representation. These crates are I/O-free — they take
   bytes in and, for COLLADA, a caller-resolved image map (COLLADA references
   external texture files; SketchUp and glTF embed them) — and never touch
   the filesystem or network themselves.

2. **Heal.** Raw mesh data from other tools is rarely watertight by Hew's
   standards: exporters triangulate everything, SketchUp emits T-junctions
   and occasional inside-out faces, and floating-point noise leaves
   near-duplicate vertices. A shared `mesh-heal` crate (used by both
   `dae-import` and `gltf-import`) runs a fixed pipeline over each mesh:
   - **Unit and up-axis normalization** — scale to meters, rotate the
     source's up-axis onto Hew's +Z.
   - **Weld** — merge vertices within a fixed tolerance and remap faces.
   - **Drop zero-area faces** — collinear sliver triangles from T-junctions.
   - **Two-sided dedup** — collapse the duplicate reversed-winding faces some
     exporters emit for "double-sided" rendering, keeping the paint of the
     painted copy. Where two solids touch face to face, both faces stay and
     each solid comes in whole.
   - **T-junction splicing** — insert vertices that sit on a neighboring
     face's edge, so half-edges pair up into a closed shell. A mesh with
     far too many such vertices is joined only in part, and the importer
     says so.
   - **Orientation** — flip a closed but inside-out shell so normals face
     outward.
   - **Coplanar merge** — rebuild a triangulated flat face back into a single
     n-gon, so it behaves as one drawable face rather than a triangle soup.
     Faces with different texture placements stay apart.

   This is boundary normalization, not silent repair of kernel invariants:
   the healing steps are geometric operations on the *input*, applied before
   anything reaches the kernel's own validated data structures. A mesh that
   is still non-manifold after healing is split at the offending edges into
   separate open shells — the geometry is unchanged, and the import report
   says so loudly. Anything still invalid after that is handed to the
   kernel, which refuses it and reports why.

3. **Build Objects.** The kernel's `Document::ingest` takes the healed
   geometry, now expressed as a format-independent recipe (materials,
   meshes, component definitions, instances, groups). This is the same
   insertion path used for loading a `.hew` file: it creates Objects,
   resolves materials into the document's palette, wires up component
   definitions and instances, and reports which meshes became watertight
   solids, which are open ("leaky") shells, and which were skipped outright
   as invalid. Import is additive and undoable as a single step — it never
   touches existing geometry, and one undo removes everything an import
   added.

### What survives from each format

| | Names | Hierarchy / instancing | Materials & textures | Tags / layers | Guides |
|---|---|---|---|---|---|
| COLLADA `.dae` | Yes | Yes (nodes, component instancing) | Yes | No | No |
| SketchUp `.skp` | Yes | Yes (components/groups as instances) | Yes | Yes (layers → tags) | Yes |
| glTF / GLB | Yes (node/mesh names) | No — instancing flattens to independent Objects | Yes, with metallic and roughness factors; deduplicated by content (identical materials collapse to one) | No | No |

## Metallic, roughness and opacity in GLB, USDZ and glTF

A material with physically based properties exports its metallic and
roughness to GLB and USDZ, and glTF import reads them back. STL and 3MF
are unaffected.

**GLB export.** A material with physically based properties writes its
own `metallicFactor` and `roughnessFactor`. A plain material writes `0.0`
and `0.8`, as every Hew export has. A material with opacity below 100%
writes `"alphaMode": "BLEND"`, plain or not, so a viewer blends it instead
of drawing it opaque; an opaque material writes no `alphaMode`. A model
with only opaque plain materials exports the same bytes as before these
fields existed.

**USDZ export.** A material with physically based properties writes its
own `inputs:metallic` and `inputs:roughness`; a plain one writes 0 and
0.8. Materials are told apart by color, opacity, metallic and roughness.
A plain material's prim is named `Color_RRGGBB`, or `Color_RRGGBBAA` when
it is not opaque. One with physically based properties adds
`_M<metallic>_R<roughness>` with the decimal point written `p`, as in
`Color_FF0000_M1_R0p25`. USDZ carries no textures.

**glTF import.** The two factors are read as the file gives them and
clamped to 0 through 1. The material is plain when they are (0, 1),
(0, 0.8) or (1, 1), each to within 0.001; any other pair gives the
material physically based properties with both values. (0, 0.8) is what
Hew writes for a plain material, (1, 1) is what a file that states
neither factor reads as, and (0, 1) is Hew's own plain. A file from
another tool that states any other pair draws with reflections when
View ▸ Realistic Materials is on.

A Mirror or Glass material survives a GLB export and import with its
metallic, roughness and opacity.

## SketchUp import provenance

`.skp` import is powered by **Skpwright**
(https://github.com/hew3d/skpwright, published on crates.io as `skpwright`), a
clean-room SketchUp file reader written specifically for this purpose. It is
derived solely from:

- self-authored test files, built and inspected independently;
- those same files' COLLADA exports, used as ground truth to cross-check the
  binary reader's output;
- public knowledge of the MFC `CArchive` serialization convention that
  SketchUp's file format is built on.

No Trimble SketchUp SDK material — headers, constants, or format knowledge
obtained under Trimble's license — exists anywhere in Skpwright or in Hew's
dependency chain on it. That separation is a hard project rule, not a
one-time check: every future change to Skpwright or `crates/skp-import` must
keep holding it.

**Supported, read and write: every SketchUp version, 3 through 2027.**
SketchUp 2021 to 2027 save a ZIP container, the free web app included, so a
`.skp` saved today is one of those seven. SketchUp 3 to 8 and 2013 to 2020
save the older stream format; SketchUp 2017, the last free desktop
version, is one of them, and many existing models still carry it. Hew reads
the version from the file and writes each one as its own. All come out of the same
reader as the same model: the importer's test suite holds
every corpus file's 2026 save to its fully decoded 2017 original, and a
10.7 MB production model imports to the same document from either.

**Known limitations:**
- A file is read by its body, not its header's version: a stream
  container or a ZIP container goes to Skpwright whatever version the header
  says. A stream file of a release Skpwright does not list (a header number
  that is no SketchUp release, such as 9 to 12, or a year later than any it
  knows) is read as far as
  Skpwright can read it and opens with a warning that its release is
  unlisted; it is refused, with its version, only when Skpwright itself
  cannot read it (an error, or nothing in it). Saving it back writes the
  nearest release Skpwright writes, and the writer's notes say so. An intact
  file whose container is neither layout and whose version is not one the
  reader decodes is refused with its version; a file of a decoded
  version that is cut short or damaged is reported as such instead.
- SketchUp's public versions are 3 to 8, then the years 2013 and later; it never had releases 9 to 12. A file header carries 13 to 27 for 2013 to 2027, and that number belongs to Skpwright's code only: every message, note and document names the version as "SketchUp 2014", never "14". A header number from 9 to 12 is no SketchUp release.
- What gates opening in SketchUp is the model revision, not the header's version or label: revision 18 and below open in SketchUp 2027, and SketchUp 2027 desktop refuses a hand-edited file of revision 19 or above (the web app accepted it; no real file above 18 exists). Hew reads any revision (one above 18 as 18) and writes the revision of the version chosen: 11 for SketchUp 2021, 13 for 2022 and 2023, 14 for 2024, 17 for 2025 and 2026, and 18 for 2027. The file to hand someone on SketchUp 2021 to 2025 is the one saved as their version or an older one.
- Hatch patterns, environments, snaps, procedures, layer line styles, the current style record and layer page behaviors are kept through a save back verbatim but are neither shown nor editable; an open reports a count of each kind in one line.
- Geo reference (coordinate reference system) opens and is shown read-only at the top of Model Info; `hew.geo.get` / `hew.geo.set` read and set it. Layer folders map to tags, and scene timing, guide dash and the section plane's look are kept.
- Physically based materials: metallic and roughness are editable (sliders and presets in the material palette, `hew.material.set_pbr`). They are drawn with reflections of a built-in studio when View ▸ Realistic Materials is on, and with a Phong approximation when it is off. Of the maps, only the normal map is drawn; the maps and the workflow are kept as the file held them.
- `compat` is deprecated: name the version instead. With `skp` it writes `skp2026`; with `skp2021` to `skp2027` it has no effect; with `hew` or a version from SketchUp 3 to 2020 it is refused, as `invalid_params` when the format is named and as `format_mismatch` when the format comes from the path or the working file.
- A save back matches the file's scenes (pages) to Hew's by name, so a scene renamed in Hew loses the file-side state of the page it replaces (its display name, timing, environment, hidden entities, style, and shadow and thumbnail settings).
- A record a future SketchUp version adds to the container SketchUp 2021
  to 2027 save is reported in the import warnings, not silently dropped.
- Section planes: the cut of the scene the file was saved on, or else the
  model's own active plane, becomes Hew's section plane, from either
  format. Hew has one section plane, so a deactivated plane and planes
  inside groups and components are not imported.
- A `.skp` cannot hold everything a Hew document can (for example, curved
  surfaces are written as smooth facets, and an object with several tags
  keeps only its first). Writing reports what it simplified; the `.hew`
  format remains the lossless one.
- A face that shows a texture only through the paint of its group or
  component is positioned by SketchUp when the file opens there, whatever
  the file says. On a face that was reversed in the source, the texture
  can look mirrored in SketchUp. Hew stores its own position for such a
  face, measured in a nominal 1 inch tile, and reads it back exactly.
- A tag's custom line style, one beyond SketchUp's twelve stock styles, is
  saved as a solid line, and the save says so. Skpwright does not write
  custom styles yet.
- SketchUp 2017 and older files have no place for a section's fill or its
  color. A save to one of those releases says so.
- A tag named "Layer0" in Hew is written as a layer named "Layer0#1",
  because the file's default layer owns the name. Hew reads it back as
  "Layer0"; SketchUp shows "Layer0#1".
- A save back does not keep the preview images of components and styles.
  SketchUp makes them again.
- Guides inside a group or component that the file shows nowhere (hidden,
  or not placed) are not imported, and a save keeps them in the file.
  After the group or component is unhidden or placed in Hew, they appear
  once the file is saved and opened again.
- A part with a face that is not flat to within 1 mm is left out on open
  and listed under Parts left out. A model drawn very far from the origin
  can reach this through rounding in the file alone.
- As with all imports, a mesh that is still non-manifold after healing
  imports as separate open shells with a warning; geometry the kernel
  rejects outright is skipped and reported, not repaired.

## Known limitations & future work

- **Non-manifold input is split or reported, never fixed.** Across every
  import path, a mesh that is still non-manifold after the healing pipeline
  imports as separate open shells, split at the offending edges with the
  geometry left untouched, and the import report calls it out. A face or
  mesh that the kernel's topology validator still rejects is dropped and
  listed with its reason. Hew will not silently produce a solid that
  doesn't match its source; this is a deliberate project-wide rule, not a
  gap to be closed later.
- **glTF/GLB flattens component instancing.** glTF has no first-class concept
  of a shared, editable component, so repeated geometry re-imports as
  independent Objects rather than instances of one definition. `.hew`,
  `.dae`, and `.skp` all preserve instancing; glTF is interchange-only in
  this respect.
- **glTF/GLB material identity collapses to content.** Materials that share
  a color, a texture, and the same metallic and roughness merge into one on
  import, even if the source file gave them distinct names or slots. The
  three plain pairs below count as the same metallic and roughness.
- **Metallic and roughness maps are not exported.** A material that carries
  a metallic or roughness map exports its two factors without the map. Such
  a material usually holds 1 and 1, so another viewer draws it fully
  metallic and fully rough where the map would have varied it. Hew's own
  view does the same, because it does not draw those maps either.
- **glTF import does not read `alphaMode` or the metallic-roughness
  texture.** Opacity comes from the base color's alpha alone.
- **Three metallic and roughness pairs import as plain**: (0, 1), (0, 0.8)
  and (1, 1). A material that means one of them comes in without physically
  based properties, including a Hew material set to exactly (0, 0.8) or
  (1, 1) and exported.
- **Curved/faceted surfaces stay triangulated on glTF import.** Coplanar
  merge only reconstructs a face where the source triangles are actually
  coplanar; genuinely curved geometry keeps its triangle-fan structure.
- **STL import carries no structure.** STL is a bare triangle soup — no
  names, materials, units, or instancing — so imported parts arrive as
  anonymous solids at the unit the user picks.
- **No OBJ or 3MF import**, and no OBJ export.
- **STEP/IGES is planned but not started.** It is scoped as an OpenCASCADE
  sidecar process rather than an in-process crate, reflecting how much
  heavier a full B-rep converter is than a mesh importer.
