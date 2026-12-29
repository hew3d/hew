# Hew — Roadmap

Hew is already featureful and very usable today. Native apps are
available for macOS, Windows, and Linux, and the same full app runs
in any modern browser at [app.hew3d.com](https://app.hew3d.com) — no
reduced tier, no account. If you learned 3D modeling on SketchUp, your
muscle memory works here.

This doc answers two questions: what works now, and where Hew is going.

## What works now

**The SketchUp moves.** Draw on any face or plane — lines, rectangles,
circles, arcs, polygons — and push/pull the result into a solid. A face
behaves exactly like the ground: loose lines stay, a shape hanging over a
face's edge splits into a part that grows the solid and a part that makes
a new one, and moving a shape onto another arranges them.
Orbit, pan, and zoom, same mouse buttons, and fly through a model by
holding the right mouse button and steering with W, A, S, D. Inference snapping everywhere,
mostly the same shortcuts. Follow Me sweeps profiles into moldings,
spheres, and goblets. Offset, Slice, through-cuts, and Move/Rotate/Scale
with copy and `3x` arrays. Move picks up a drawn corner and its lines
follow; moving or rotating a line keeps the shape around it joined.

**Click or drag.** Every tool with a start and an end takes either
click, move, click or press, drag, release, as in SketchUp. Standard
views keep your zoom, X-ray and Wireframe on the View menu let you
snap to and select hidden geometry, and a strip along the top of the
viewport shows the path from Model down to what you clicked, so you can
see which group or component it lives in without opening anything.

**Solids that stay solid.** Every extrusion is a discrete, watertight
object. Nothing welds to a neighbor by accident, nothing goes hollow;
Union, Subtract, and Intersect run only when you ask. Model Health
lists what an imported model holds that isn't solid, and the Make Solid
wizard closes what can be closed. A drawn circle
stays a true circle underneath its facets, so exports can re-facet it
at any smoothness.

**Precision.** Type exact sizes mid-gesture — `24cm`, `9.5"`,
feet-and-inches. Tape measure, protractor, guides, linear and radial
dimensions, leader text, and solid 3D text. Measure an edge, type what
it should be, and the model — or just one part — rescales to match.
Settings ▸ Units has a Precision choice, and a readout that has been
rounded shows a `~` so you can tell it from an exact value.

**Reference pictures.** Drop a floor plan or photo onto the viewport
(or File ▸ Import Image…), size it by dragging, typing a width, or with
the Tape Measure, and trace over it.

**Organization.** Nested groups, components that edit once and update
everywhere, tags with per-tag visibility, saved Scenes, an outliner on
every platform, and a personal Library of your components, materials,
and models — each item an ordinary `.hew` file. The Library also takes
shared items from sources other people publish on GitHub, GitLab,
Codeberg, or any website, and tells you when a source has something
newer. View in 3D turns any component or model in the Library around
before you insert it, with part sizes and X-ray.

**Plugins.** Add-ons made by other people, installed from the Hew
plugin list or from a file. A plugin adds commands, menu items, toolbar
buttons, windows, print pages, Shop Mode lists, and file formats, and
can do only what you allowed when you installed it. No plugin gets a
permission for the internet. In Chromium browsers and in the Windows
app a plugin's window can still send data out, and Hew warns you before
you install one. The plugin API is 0.x and still changes between
releases.

**Models on your own website.** Each release includes a small viewer
you upload to your own site next to a `.hew` file. One HTML tag shows
the model in a 3D view that visitors can orbit and click through part
by part. Hew hosts nothing, and the page loads the model only when a
visitor asks for it.

**Materials.** Flat colors and image textures at real-world scale,
painted per face or per object, with opacity and drag-the-pins texture
positioning.

**Paper and the shop.** Print at an exact drawing scale from every
platform, browser included — or at 1:1, tiled across pages with trim
marks and a scale bar, for full-size templates you tape together at the
bench. Vector line art, direct PDF export, a cut-list page. Shop Mode
puts the model on any phone via a QR code: tap a part for its size,
check the parts list, view it in AR on an iPhone or iPad.

**Files that are yours.** The native `.hew` format is an open,
documented container, and from 1.5.1 an older Hew opens a file saved by
a newer one and keeps what it doesn't understand. A SketchUp `.skp` opens as a document and saves
back in the format it came in, scenes and tags included.
File ▸ Revert to Saved goes back to the last saved state.

| Format | Import | Export |
|---|---|---|
| `.hew` (native) | yes | yes |
| SketchUp (`.skp`, every version: SketchUp 3 through 2027) | yes | yes |
| glTF / GLB | yes | yes |
| COLLADA (`.dae`) | yes | — |
| STL | yes | yes |
| 3MF | — | yes |
| USDZ | — | yes |
| SVG line drawing | — | yes |

**Trustworthy underneath.** The kernel is deterministic — the same
steps always produce the same result, so bugs reproduce instead of
haunting. Undo never corrupts a model. Anything Hew refuses to do, it
explains in plain language and leaves your geometry untouched.

## Where it's going

### Near-term
- Near 100% parity with SketchUp's built-in tools, plus the jobs of
  its most popular extensions where they fit Hew's model — radial
  arrays, section fill, animation export, and cutting
  diagrams among the known gaps; the
  [SketchUp comparison](https://hew3d.com/compare/sketchup/) is the
  complete accounting, and its "no" cells are the to-do list
- STEP/IGES import and export, for interchange with engineering CAD
- DWG/DXF for the architectural crowd
- Chamfer/fillet
- Push/pull an outer face past its own holes (the one push/pull case
  still refused)
- A single-file form of the model viewer — one self-contained HTML
  file carrying the model and the viewer, for sending as an attachment —
  and a baked preview, so a model can be shown on a web page without
  publishing its `.hew` file
- A bring-your-own-cloud Library — point the browser's Library at a
  WebDAV server you control (Nextcloud, a NAS) so it follows you
  without any Hew account or Hew server involved
- "Play" mode with object constraints

### Longer-term
- Signed Windows installers — dependent on Hew becoming "notable"
- Plugins: signed packages, so Hew can say who made one; a way for a
  plugin to reach a host the person approved; and tools drawn in the
  viewport
- Multi-user collaboration

### Maybe
- An out-of-process kernel option for very large models — not sure if
  it's needed
- A WebGPU rendering path — dependent on support for all platforms in
  the underlying framework
- iOS and Android mobile apps instead of the current PWA
- Target UX "views" that hyper-focus on alternate workflows. BIM as a
  workflow? Parametric CAD? CAM?

## What Hew will never do

- Silently repair geometry. An operation that would produce an
  invalid solid fails with a clear error instead of being patched up
  behind your back.
- Merge geometry implicitly. Objects never weld together on their own.
  Combining is always your explicit act.
- Raw mesh editing. Hew works in whole, watertight objects. An
  operation that would tear one open is refused.

---

The engineering-level inventory behind this summary — every shipped
behavior, deferred edge case, and known gap in full detail — is
[agents/ROADMAP.md](agents/ROADMAP.md).
