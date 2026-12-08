/**
 * The app's order of work for the fonts of a PDF (docs/design/pdf-fonts.md
 * decision 19), kept apart from the wasm module and the canvas so a test can
 * stub every dependency:
 *
 *   1. plan with no fonts;
 *   2. no faces needed: keep that `uncovered`, go to 5;
 *   3. load every planned face; if any fails keep step 1's `uncovered`, pass
 *      no fonts, go to 5;
 *   4. add the fonts to the spec and plan again; keep that `uncovered`;
 *   5. replace each uncovered text item, in place, with a mask item;
 *   6. build; if that fails and fonts were passed, redo 5 and 6 once with no
 *      fonts and step 1's `uncovered`.
 *
 * Nothing the caller passes is mutated.
 */

export type PdfFace = 'sans' | 'arabic'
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

export async function assemblePdf(deps: AssembleDeps, spec: AssembleSpec, blobs: Uint8Array[]): Promise<Uint8Array> {
  const { fonts: _drop, ...rest } = spec
  void _drop
  const bare: AssembleSpec = rest
  const plan1 = deps.plan(bare, blobs)

  let fontSpec: AssembleSpec | null = null
  let fontBlobs: Uint8Array[] = blobs
  if (plan1.faces.length > 0) {
    const files = await deps.loadFonts(plan1.faces)
    if (files !== null) {
      fontBlobs = blobs.slice()
      const entries: NonNullable<AssembleSpec['fonts']> = []
      for (const f of files) {
        fontBlobs.push(f.bytes)
        entries.push({ face: f.face, bold: f.bold, blob: fontBlobs.length - 1 })
      }
      fontSpec = { ...bare, fonts: entries }
    }
  }

  if (fontSpec === null) {
    const m = withMasks(deps, bare, blobs, plan1.uncovered)
    return deps.buildPdf(m.spec, m.blobs)
  }
  try {
    // Inside the fallback: a failure of the second plan takes the same
    // no-fonts route as a failed build (step 6).
    const uncovered = deps.plan(fontSpec, fontBlobs).uncovered
    const m = withMasks(deps, fontSpec, fontBlobs, uncovered)
    return deps.buildPdf(m.spec, m.blobs)
  } catch {
    const m = withMasks(deps, bare, blobs, plan1.uncovered)
    return deps.buildPdf(m.spec, m.blobs)
  }
}
