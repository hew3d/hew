/**
 * Save PDF… (docs/design/printing.md §9b): the same pages the print dialog
 * composes, written by Hew's own PDF writer (`crates/pdfwrite`, reached
 * through wasm `build_pdf`) — exact page sizes, no OS print dialog, identical
 * on desktop, web, and the phone. Vector Line-art pages stay vector (PDF
 * paths); raster pages embed as JPEG (or Flate RGB for PNG); the page
 * furniture goes in as paths/text/rects from the SAME item list the DOM page
 * draws, so the PDF and the print root agree by construction.
 */
import { build_pdf, pdf_text_plan } from '../wasm/pkg/wasm_api.js'
import { assemblePdf, type AssembleSpec, type TextPlan } from './assemblePdf'
import { assertNever, type FurnitureItem, type ShapeOp } from './furniture'
import type { PrintLayout, TileSpec } from './layout'
import { createMaskMaker } from './pdfMask'
import { loadPdfFonts, loadPdfJapaneseFont } from './pdfFonts'
import { arrowheadPath, labelAnchor, labelHalfSizeMm, LINE_ART_WEIGHTS_MM, type AnnotationOverlay, type LineDrawingData } from './lineArt'

/**
 * Test seam (e2e `print.lastPdfPlan`): called with every spec the font plan
 * ran on and the plan it returned. Off unless the test harness installs it.
 */
let planTap: ((spec: AssembleSpec, plan: TextPlan) => void) | null = null
export function setPdfPlanTap(tap: typeof planTap): void {
  planTap = tap
}

/** Items in mm from the page's top-left (pdfwrite's contract). */
export type PdfItem =
  | { kind: 'jpeg' | 'rgb'; data: number; w: number; h: number; rect: PdfRect }
  | { kind: 'path'; segs: number[][]; width_mm: number; dash?: number[]; gray: number; clip?: PdfRect }
  | { kind: 'text'; x: number; y: number; size_mm: number; bold: boolean; text: string; gray: number; align: 'left' | 'center' | 'right'; rotate?: number; builtin?: boolean; origin?: 'annotation' }
  | { kind: 'mask'; x: number; y: number; align: 'left' | 'center' | 'right'; rotate: number; w: number; ascent: number; descent: number; blob: number; px_w: number; px_h: number; gray: number }
  | { kind: 'rect'; rect: PdfRect; stroke_mm?: number; fill_gray?: number; gray: number }
  /** A plugin path (M5 D21): ops in mm from the top-left, gray levels, paint when present. */
  | { kind: 'shape'; ops: ShapeOp[]; fill?: number; stroke?: number; width_mm: number }
export interface PdfRect {
  x: number
  y: number
  w: number
  h: number
}
export interface PdfPageSpec {
  w_mm: number
  h_mm: number
  items: PdfItem[]
}
export interface PdfSpec {
  title: string
  pages: PdfPageSpec[]
}

/**
 * Furniture items → PDF items (pure). `rgb` holds the page's decoded plugin
 * images, indexed as `image` items index them; each distinct image used is
 * appended to `blobs` once and named by its index there (`seen`, shared by
 * the pages of one document, maps an image's data to its blob). An image index with no entry draws
 * nothing. An unknown kind throws (the exhaustive check).
 */
export function furnitureToPdfItems(items: FurnitureItem[], rgb: { data: Uint8Array; w: number; h: number }[] = [], blobs: Uint8Array[] = [], seen: Map<Uint8Array, number> = new Map()): PdfItem[] {
  const out: PdfItem[] = []
  for (const it of items) {
    switch (it.kind) {
      case 'line':
        out.push({ kind: 'path', segs: [[it.x1, it.y1, it.x2, it.y2]], width_mm: it.widthMm, dash: it.dash, gray: it.gray })
        break
      case 'text':
        out.push({ kind: 'text', x: it.x, y: it.y, size_mm: it.sizeMm, bold: it.bold === true, text: it.text, gray: it.gray, align: it.align, ...(it.rotate !== undefined && it.rotate !== 0 ? { rotate: it.rotate } : {}), ...(it.role === 'title-brand' ? { builtin: true } : {}) })
        break
      case 'rect':
        out.push({ kind: 'rect', rect: { x: it.x, y: it.y, w: it.w, h: it.h }, stroke_mm: it.strokeMm, fill_gray: it.fillGray, gray: it.gray ?? 0 })
        break
      case 'shape':
        out.push({ kind: 'shape', ops: it.ops, fill: it.fillGray, stroke: it.strokeGray, width_mm: it.widthMm })
        break
      case 'image': {
        const img = rgb[it.image]
        if (img === undefined) break
        let data = seen.get(img.data)
        if (data === undefined) {
          data = blobs.push(img.data) - 1
          seen.set(img.data, data)
        }
        out.push({ kind: 'rgb', data, w: img.w, h: img.h, rect: { x: it.x, y: it.y, w: it.w, h: it.h } })
        break
      }
      default:
        assertNever(it)
    }
  }
  return out
}

/** A vector tile → PDF paths (mm), clipped to the image rect. */
export function vectorTileToPdfItems(
  drawing: LineDrawingData,
  tile: TileSpec,
  ratio: number,
  opts: { hiddenDashed: boolean; annotations: AnnotationOverlay | null },
): PdfItem[] {
  const r = tile.modelRect
  if (r === null) return []
  const k = ratio * 1000
  const img = tile.imageRectMm
  const toMm = (x: number, y: number): [number, number] => [img.x + (x - r.x) * k, img.y + (r.y + r.h - y) * k]
  const byKind: Record<number, number[][]> = { 0: [], 1: [], 2: [], 3: [], 4: [] }
  const c = drawing.coords
  const slack = 1 / k
  for (let i = 0; i < drawing.kinds.length; i++) {
    const kind = drawing.kinds[i]
    if (kind === 4 && !opts.hiddenDashed) continue
    const o = i * 4
    const minX = Math.min(c[o], c[o + 2])
    const maxX = Math.max(c[o], c[o + 2])
    const minY = Math.min(c[o + 1], c[o + 3])
    const maxY = Math.max(c[o + 1], c[o + 3])
    if (maxX < r.x - slack || minX > r.x + r.w + slack || maxY < r.y - slack || minY > r.y + r.h + slack) continue
    const a = toMm(c[o], c[o + 1])
    const b = toMm(c[o + 2], c[o + 3])
    byKind[kind].push([a[0], a[1], b[0], b[1]])
  }
  const clip: PdfRect = { x: img.x, y: img.y, w: img.w, h: img.h }
  const out: PdfItem[] = []
  const emit = (kind: number, widthMm: number, dash?: number[]): void => {
    if (byKind[kind].length === 0) return
    out.push({ kind: 'path', segs: byKind[kind], width_mm: widthMm, dash, gray: 0, clip })
  }
  emit(4, LINE_ART_WEIGHTS_MM.hidden, [1.5, 1])
  emit(2, LINE_ART_WEIGHTS_MM.soft)
  emit(0, LINE_ART_WEIGHTS_MM.hard)
  emit(1, LINE_ART_WEIGHTS_MM.silhouette)
  emit(3, LINE_ART_WEIGHTS_MM.section)
  if (opts.annotations !== null) {
    const a = opts.annotations
    const segs: number[][] = []
    for (let i = 0; i + 3 < a.segments.length; i += 4) {
      const p = toMm(a.segments[i], a.segments[i + 1])
      const q = toMm(a.segments[i + 2], a.segments[i + 3])
      segs.push([p[0], p[1], q[0], q[1]])
    }
    // Each arrowhead is two wings: the points arrive as tip, end, tip, end.
    const wings: [number, number][] = []
    arrowheadPath(a.arrows ?? [], 1 / k, (x, y) => {
      wings.push(toMm(x, y))
      return ''
    })
    for (let i = 0; i + 1 < wings.length; i += 2) segs.push([...wings[i], ...wings[i + 1]])
    if (segs.length > 0) out.push({ kind: 'path', segs, width_mm: LINE_ART_WEIGHTS_MM.annotation, gray: 0, clip })
    for (const l of a.labels) {
      const at = labelAnchor(l, 1 / k)
      const p = toMm(at.x, at.y)
      // Left out only when its whole box misses the image: the preview
      // shows whatever part of a label is inside.
      const half = labelHalfSizeMm(l.text)
      if (p[0] + half.w < img.x || p[0] - half.w > img.x + img.w || p[1] + half.h < img.y || p[1] - half.h > img.y + img.h) continue
      // Baseline ≈ centre + 0.35 em for a 3 mm label.
      out.push({ kind: 'text', x: p[0], y: p[1] + 1.05, size_mm: 3, bold: false, text: l.text, gray: l.detached ? 0.3 : 0, align: 'center', origin: 'annotation' })
    }
  }
  return out
}

/** The pixel size in a JPEG's frame header, or null when there is none. */
function jpegSize(data: Uint8Array): { w: number; h: number } | null {
  let i = 2 // past the start-of-image marker
  while (i + 8 < data.length && data[i] === 0xff) {
    const marker = data[i + 1]
    if (marker === 0xff) {
      i += 1 // a fill byte
      continue
    }
    // SOF0 to SOF15, less the Huffman, JPEG-extension and arithmetic tables.
    if (marker >= 0xc0 && marker <= 0xcf && marker !== 0xc4 && marker !== 0xc8 && marker !== 0xcc) {
      return { h: (data[i + 5] << 8) | data[i + 6], w: (data[i + 7] << 8) | data[i + 8] }
    }
    i += 2 + ((data[i + 2] << 8) | data[i + 3])
  }
  return null
}

/**
 * RGBA rows to RGB rows with the alpha blended onto white (pure). Fully
 * transparent pixels come out white, opaque ones unchanged.
 */
export function flattenAlpha(rgba: Uint8Array): Uint8Array {
  const rgb = new Uint8Array((rgba.length / 4) * 3)
  for (let i = 0, j = 0; i < rgba.length; i += 4, j += 3) {
    const a = rgba[i + 3]
    for (let k = 0; k < 3; k++) rgb[j + k] = Math.round((rgba[i + k] * a + 255 * (255 - a)) / 255)
  }
  return rgb
}

/**
 * Decode a page bitmap into raw RGB rows (top first) for the Flate path.
 * `onWhite` flattens transparency onto white (plugin images); without it
 * the alpha is dropped as it was before.
 */
async function blobToRgb(blob: Blob, onWhite = false): Promise<{ data: Uint8Array; w: number; h: number }> {
  const bitmap = await createImageBitmap(blob)
  const canvas = document.createElement('canvas')
  canvas.width = bitmap.width
  canvas.height = bitmap.height
  const ctx = canvas.getContext('2d')
  if (ctx === null) throw new Error('2D canvas unavailable')
  ctx.drawImage(bitmap, 0, 0)
  const img = ctx.getImageData(0, 0, canvas.width, canvas.height)
  bitmap.close?.()
  // ImageData is clamped bytes; the same bytes as a Uint8Array for the helpers.
  const px = new Uint8Array(img.data.buffer, img.data.byteOffset, img.data.byteLength)
  const rgb = onWhite ? flattenAlpha(px) : stripAlpha(px)
  canvas.width = 0
  return { data: rgb, w: img.width, h: img.height }
}

function stripAlpha(rgba: Uint8Array): Uint8Array {
  const rgb = new Uint8Array((rgba.length / 4) * 3)
  for (let i = 0, j = 0; i < rgba.length; i += 4, j += 3) {
    rgb[j] = rgba[i]
    rgb[j + 1] = rgba[i + 1]
    rgb[j + 2] = rgba[i + 2]
  }
  return rgb
}

export interface PdfPageInput {
  tile: TileSpec
  furniture: FurnitureItem[]
  /** The page's layout (segments of a job may differ). */
  layout: PrintLayout
  /** Raster page bitmap (JPEG or PNG blob), or null for a vector page. */
  raster: Blob | null
  /** Vector drawing for this page (Line art), or null. */
  vector: { drawing: LineDrawingData; ratio: number; hiddenDashed: boolean; annotations: AnnotationOverlay | null } | null
  /** Furniture only (a cut-list page). */
  blank?: boolean
  /** The page's plugin images as PNG bytes, indexed as `image` furniture items index them. */
  images?: Uint8Array[]
}

/**
 * Compose and build the PDF bytes for a job. Vector pages need `vector`;
 * raster pages need their blobs.
 */
export async function buildPrintPdf(args: { pages: PdfPageInput[]; title: string }): Promise<Uint8Array> {
  const blobs: Uint8Array[] = []
  const pages: PdfPageSpec[] = []
  // One decode and one blob per distinct plugin image: the store hands the
  // same bytes object to every page that uses one image.
  const decoded = new Map<Uint8Array, Promise<{ data: Uint8Array; w: number; h: number }>>()
  const seen = new Map<Uint8Array, number>()
  const decodeOnce = (png: Uint8Array) => {
    let d = decoded.get(png)
    if (d === undefined) {
      d = blobToRgb(new Blob([new Uint8Array(png)], { type: 'image/png' }), true)
      decoded.set(png, d)
    }
    return d
  }
  for (const p of args.pages) {
    const items: PdfItem[] = []
    const r = p.tile.imageRectMm
    if (p.blank === true) {
      // furniture only
    } else if (p.vector !== null && p.raster === null) {
      items.push(...vectorTileToPdfItems(p.vector.drawing, p.tile, p.vector.ratio, { hiddenDashed: p.vector.hiddenDashed, annotations: p.vector.annotations }))
    } else if (p.raster !== null) {
      if (p.raster.type === 'image/jpeg') {
        const data = new Uint8Array(await p.raster.arrayBuffer())
        blobs.push(data)
        // The GPU may have rendered the page smaller than planned.
        items.push({ kind: 'jpeg', data: blobs.length - 1, ...(jpegSize(data) ?? p.tile.imagePx), rect: { x: r.x, y: r.y, w: r.w, h: r.h } })
      } else {
        const rgb = await blobToRgb(p.raster)
        blobs.push(rgb.data)
        items.push({ kind: 'rgb', data: blobs.length - 1, w: rgb.w, h: rgb.h, rect: { x: r.x, y: r.y, w: r.w, h: r.h } })
      }
    }
    const images = await Promise.all((p.images ?? []).map(decodeOnce))
    items.push(...furnitureToPdfItems(p.furniture, images, blobs, seen))
    pages.push({ w_mm: p.layout.page.paper.w, h_mm: p.layout.page.paper.h, items })
  }
  return buildPdfFromSpec({ title: args.title, pages }, blobs)
}

/** The writer's whole path for one spec: font plan, font loading, masks, `build_pdf`. */
export async function buildPdfFromSpec(spec: PdfSpec, blobs: Uint8Array[]): Promise<Uint8Array> {
  return assemblePdf(
    {
      plan: (s, b) => {
        const plan = JSON.parse(pdf_text_plan(JSON.stringify(s), b)) as TextPlan
        planTap?.(s, plan)
        return plan
      },
      loadFonts: loadPdfFonts,
      loadJapanese: loadPdfJapaneseFont,
      makeMask: createMaskMaker(),
      buildPdf: (s, b) => build_pdf(JSON.stringify(s), b),
    },
    spec as AssembleSpec,
    blobs,
  )
}
