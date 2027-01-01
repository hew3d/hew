/**
 * The app's order of work for the fonts of a PDF (docs/design/pdf-fonts.md
 * decision 19), kept apart from the wasm module and the canvas so a test can
 * stub every dependency:
 *
 *   1. plan with no fonts;
 *   2. no faces needed: keep that `uncovered`, go to 5;
 *   3. load every planned bundled face; if any fails keep step 1's
 *      `uncovered`, pass no fonts, go to 5. A planned Japanese face comes
 *      from a second source (docs/design/japanese-pdf-font.md D14); having
 *      none costs only that face;
 *   4. add the fonts to the spec and plan again; keep that `uncovered`;
 *   5. replace each uncovered text item, in place, with a mask item;
 *   6. build; if that fails with a Japanese font, redo 4 to 6 without it
 *      (D15); if it fails with fonts, redo 5 and 6 once with no fonts and
 *      step 1's `uncovered`.
 *
 * Nothing the caller passes is mutated.
 */

export type PdfFace = 'sans' | 'arabic' | 'japanese'
export interface FaceNeed {
  face: PdfFace
  bold: boolean
}
/** Zero-based `page` and `item` indexes. */
export interface Uncovered {
  page: number
  item: number
  text: string
}
export interface TextPlan {
  faces: FaceNeed[]
  uncovered: Uncovered[]
}
export interface FontFile {
  face: PdfFace
  bold: boolean
  bytes: Uint8Array
}
/** The installed Japanese font (docs/design/japanese-pdf-font.md D14); `bold` null: the regular file serves both weights. */
export interface JapaneseFont {
  regular: Uint8Array
  bold: Uint8Array | null
}
export interface AssembleTextItem {
  kind: 'text'
  x: number
  y: number
  size_mm: number
  bold: boolean
  text: string
  gray: number
  align: 'left' | 'center' | 'right'
  rotate?: number
  builtin?: boolean
  /** Where the string came from, to pick the preview's font stack for a mask. Absent: page furniture. */
  origin?: 'annotation'
}
export interface AssembleMaskItem {
  kind: 'mask'
  x: number
  y: number
  align: 'left' | 'center' | 'right'
  rotate: number
  w: number
  ascent: number
  descent: number
  blob: number
  px_w: number
  px_h: number
  gray: number
}
export interface AssembleSpec {
  title: string
  pages: { w_mm: number; h_mm: number; items: any[] }[] // eslint-disable-line @typescript-eslint/no-explicit-any
  fonts?: { face: PdfFace; bold: boolean; blob: number }[]
}
export interface MaskImage {
  /** Image width in mm. */
  w: number
  ascent: number
  descent: number
  /** Pen origin's distance from the image's left edge, mm. Default 0. */
  left?: number
  /** The string's advance width, mm; where `align` measures from. Default `w`. */
  advance?: number
  px_w: number
  px_h: number
  alpha: Uint8Array
}
export interface AssembleDeps {
  plan(spec: AssembleSpec, blobs: Uint8Array[]): TextPlan
  /** null when any face failed to load. */
  loadFonts(faces: FaceNeed[]): Promise<FontFile[] | null>
  /** The second font source, for the Japanese face; null when there is none. */
  loadJapanese?(): Promise<JapaneseFont | null>
  makeMask(item: AssembleTextItem): MaskImage
  buildPdf(spec: AssembleSpec, blobs: Uint8Array[]): Uint8Array
}

/** `spec` with each uncovered text item replaced by a mask; masks' alpha goes after `blobs`. */
function withMasks(deps: AssembleDeps, spec: AssembleSpec, blobs: Uint8Array[], uncovered: readonly Uncovered[]): { spec: AssembleSpec; blobs: Uint8Array[] } {
  const outBlobs = blobs.slice()
  const pages = spec.pages.map((p) => ({ ...p, items: p.items.slice() }))
  for (const u of uncovered) {
    const item = pages[u.page]?.items[u.item] as AssembleTextItem | undefined
    if (item === undefined || item.kind !== 'text') continue
    let m: MaskImage
    try {
      m = deps.makeMask(item)
    } catch {
      // No usable canvas (a canvas-blocking privacy tool returns blank
      // pixels): keep the text item. With no fonts loaded the writer sets
      // it in Helvetica with its stand-ins; with fonts loaded it is written
      // as glyph 0 (notdef boxes), as in headless. Save PDF still succeeds
      // (decision 19).
      continue
    }
    outBlobs.push(m.alpha)
    // The writer aligns the image box by its width; move the anchor along
    // the baseline so the pen origin lands where the text's would.
    const rotate = item.rotate ?? 0
    const along = (len: number): number => (item.align === 'left' ? 0 : item.align === 'center' ? len / 2 : len)
    const d = along(m.w) - along(m.advance ?? m.w) - (m.left ?? 0)
    const r = (rotate * Math.PI) / 180
    const mask: AssembleMaskItem = {
      kind: 'mask',
      x: d === 0 ? item.x : item.x + d * Math.cos(r),
      y: d === 0 ? item.y : item.y + d * Math.sin(r),
      align: item.align,
      rotate,
      w: m.w,
      ascent: m.ascent,
      descent: m.descent,
      blob: outBlobs.length - 1,
      px_w: m.px_w,
      px_h: m.px_h,
      gray: item.gray,
    }
    pages[u.page].items[u.item] = mask
  }
  return { spec: { ...spec, pages }, blobs: outBlobs }
}

/** The bundled faces, then the installed Japanese font; empty when step 3 ends with no fonts. */
async function loadFiles(deps: AssembleDeps, faces: FaceNeed[]): Promise<FontFile[]> {
  const bundled = faces.filter((f) => f.face !== 'japanese')
  const files = bundled.length > 0 ? await deps.loadFonts(bundled) : []
  if (files === null) return []
  if (bundled.length === faces.length) return files
  const jp = (await deps.loadJapanese?.()) ?? null
  if (jp === null) return files
  // Both weights, whichever were planned; one blob serves both when there is one file.
  return [...files, { face: 'japanese', bold: false, bytes: jp.regular }, { face: 'japanese', bold: true, bytes: jp.bold ?? jp.regular }]
}

/** `spec` with `files` as its fonts, their bytes after `blobs`, one blob per distinct file. */
function withFonts(spec: AssembleSpec, blobs: Uint8Array[], files: readonly FontFile[]): { spec: AssembleSpec; blobs: Uint8Array[] } {
  const outBlobs = blobs.slice()
  const at = new Map<Uint8Array, number>()
  const fonts = files.map((f) => {
    let blob = at.get(f.bytes)
    if (blob === undefined) {
      blob = outBlobs.push(f.bytes) - 1
      at.set(f.bytes, blob)
    }
    return { face: f.face, bold: f.bold, blob }
  })
  return { spec: { ...spec, fonts }, blobs: outBlobs }
}

export async function assemblePdf(deps: AssembleDeps, spec: AssembleSpec, blobs: Uint8Array[]): Promise<Uint8Array> {
  const { fonts: _drop, ...rest } = spec
  void _drop
  const bare: AssembleSpec = rest
  const plan1 = deps.plan(bare, blobs)

  const all = plan1.faces.length > 0 ? await loadFiles(deps, plan1.faces) : []
  const bundled = all.filter((f) => f.face !== 'japanese')
  const attempts = bundled.length < all.length ? [all, bundled] : [all]
  for (const files of attempts) {
    if (files.length === 0) continue
    try {
      // The second plan is inside the fallback: its failure takes the same
      // route as a failed build (step 6).
      const withThem = withFonts(bare, blobs, files)
      const uncovered = deps.plan(withThem.spec, withThem.blobs).uncovered
      const m = withMasks(deps, withThem.spec, withThem.blobs, uncovered)
      return deps.buildPdf(m.spec, m.blobs)
    } catch {
      // fall through to the next, smaller set of fonts
    }
  }
  const m = withMasks(deps, bare, blobs, plan1.uncovered)
  return deps.buildPdf(m.spec, m.blobs)
}
