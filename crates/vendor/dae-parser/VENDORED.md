# Vendored: dae-parser 0.11.0

Source: https://github.com/digama0/dae-parser (crates.io `dae-parser` v0.11.0),
licensed MIT OR Apache-2.0 (see `LICENSE-MIT` / `LICENSE-APACHE`).

Why vendored: docs/dev/DEVELOPMENT.md specifies a **vendored, version-pinned**
COLLADA parser so Hew can own fixes against a frozen format. The crates.io
release ships a bug that makes it unusable for real SketchUp exports, so the
fix has to live in our tree.

## Local patches (Hew)

- `src/core/geom.rs` — `impl ParseGeom for PolygonGeom`: `NAME` was `"polygon"`
  (singular), which never matches the real `<polygons>` element. `Primitive::parse`
  therefore returned `None` for every `<polygons>`, and the unconsumed element
  tripped the `<extra>` parser with `unexpected element polygons`, aborting the
  whole document. Fixed to `"polygons"`. SketchUp emits `<polygons>` for any face
  with holes, so this is load-bearing for real models. Marked inline with
  `// HEW PATCH`.

- `src/core/meta.rs` — `Asset::parse_box`: `<created>` and `<modified>` were
  mandatory, so any file whose `<asset>` omits them failed with
  `expected <created>`. Some exporters omit both; they are metadata only, so
  they are now optional and default to an empty `MaybeDateTime::Error`.

- `src/core/scene.rs` — `Node`: parsing, `CollectLocalMaps`, `on_children` and
  `Drop` walk the `<node>` hierarchy on an explicit stack instead of recursing,
  so a file nested thousands of levels deep (generated, never real) parses and
  drops without overflowing the call stack. Parsing is split into
  `Node::parse_shallow` plus the stack loop in `Node::parse`; behavior and
  accepted input are unchanged.

- `src/core/data.rs` — an array reserves no more than its text can hold, whatever
  `count` claims; the accessor length check wraps instead of panicking on a
  huge `offset` or `count`.

- `src/core/geom.rs` — the `<vcount>` sum wraps instead of panicking;
  `<polygons>` accepts `<p>` and `<ph>` in any order (plain faces are still
  listed first). The input-list stride and the `<triangles>` and `<lines>`
  length checks wrap likewise.

- `src/core/mod.rs` — `library_animations` is read as empty: Hew never uses
  animations, and nested ones overflowed the stack.

- `src/core/data.rs`, `src/core/transform.rs`, `src/api/source.rs` —
  `<float_array>`, `<matrix>`, `<translate>`, `<rotate>` and `<scale>` are
  read as `f64`: `f32` loses millimeters in large coordinates.

- `src/fx/render.rs` — `WithSid` keeps the `opaque` attribute of its
  element, which says how `<transparent>` reads.

## Manifest changes

- Dropped the optional `nalgebra` dependency (unused; Hew has its own math).
