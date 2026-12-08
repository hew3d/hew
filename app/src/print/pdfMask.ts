/**
 * Mask items (docs/design/pdf-fonts.md decision 20): a string with a
 * character no embedded font covers is drawn whole on a canvas, in the same
 * font stack the preview uses, and handed to the PDF writer as an alpha
 * image. 600 dpi, left to right, the item's size, weight 600 for bold.
 *
 * The canvas reaches past the advance and the font box by the ink's own
 * overhang (italic tails, Arabic marks, deep descenders) plus a small
 * antialiasing margin, and reports where the pen origin sits in it so the
 * caller can keep the baseline anchor where the text item had it. A string
 * too long for the browser's canvas limits is drawn at a lower resolution;
 * its size in mm does not change.
 */
import { fontStackFor } from '../i18n/fontStack'
import type { AssembleTextItem, MaskImage } from './assemblePdf'
import { ANNOTATION_FONT_BASE } from './lineArt'
import { PAGE_FONT_BASE } from './PrintDocument'

const MASK_DPI = 600
/** Past these a browser canvas draws nothing (Safari's area cap is the strictest). */
const MAX_SIDE_PX = 16384
const MAX_AREA_PX = 16_777_216
/** Antialiasing spills about a pixel past the measured ink. */
const AA_MARGIN_PX = 2
/** Lower-resolution attempts after a canvas comes back blank for a string with ink. */
const BLANK_RETRIES = 3

function context(canvas: HTMLCanvasElement): CanvasRenderingContext2D {
  const ctx = canvas.getContext('2d', { willReadFrequently: true })
  if (ctx === null) throw new Error('2D canvas unavailable')
  return ctx
}

function setup(ctx: CanvasRenderingContext2D, item: AssembleTextItem, pxPerMm: number): void {
  const base = item.origin === 'annotation' ? ANNOTATION_FONT_BASE : PAGE_FONT_BASE
  ctx.font = `${item.bold ? 600 : 400} ${item.size_mm * pxPerMm}px ${fontStackFor(base)}`
  ctx.direction = 'ltr'
  ctx.textBaseline = 'alphabetic'
  ctx.textAlign = 'left'
}

interface Extent {
  /** Pen origin from the canvas's left edge, and baseline from its top, in px. */
  penX: number
  baseY: number
  pxW: number
  pxH: number
  advancePx: number
  /** The measured ink box is not empty. */
  inked: boolean
}

function extent(ctx: CanvasRenderingContext2D, item: AssembleTextItem, pxPerMm: number): Extent {
  setup(ctx, item, pxPerMm)
  const m = ctx.measureText(item.text)
  const sizePx = item.size_mm * pxPerMm
  const fontAscent = m.fontBoundingBoxAscent ?? sizePx * 0.8
  const fontDescent = m.fontBoundingBoxDescent ?? sizePx * 0.2
  const inkLeft = m.actualBoundingBoxLeft ?? 0
  const inkRight = m.actualBoundingBoxRight ?? m.width
  const inkAscent = m.actualBoundingBoxAscent ?? fontAscent
  const inkDescent = m.actualBoundingBoxDescent ?? fontDescent
  const penX = Math.max(0, inkLeft) + AA_MARGIN_PX
  const right = Math.max(m.width, inkRight) + AA_MARGIN_PX
  const baseY = Math.max(fontAscent, inkAscent) + AA_MARGIN_PX
  const below = Math.max(fontDescent, inkDescent) + AA_MARGIN_PX
  return {
    penX,
    baseY,
    pxW: Math.max(1, Math.ceil(penX + right)),
    pxH: Math.max(1, Math.ceil(baseY + below)),
    advancePx: m.width,
    inked: m.actualBoundingBoxLeft !== undefined && inkLeft + inkRight > 0 && inkAscent + inkDescent > 0,
  }
}

/** The largest scale (at most 1) that brings a `w` by `h` canvas inside the browser limits. */
function fitScale(w: number, h: number): number {
  return Math.min(1, MAX_SIDE_PX / w, MAX_SIDE_PX / h, Math.sqrt(MAX_AREA_PX / (w * h)))
}

const fits = (e: Extent): boolean => e.pxW <= MAX_SIDE_PX && e.pxH <= MAX_SIDE_PX && e.pxW * e.pxH <= MAX_AREA_PX

/**
 * The string as the PDF writer sets it (crates/pdfwrite `clean_text`): tab
 * through carriage return, U+0085, U+2028 and U+2029 become a space, and any
 * other control character is removed.
 */
function writerText(text: string): string {
  return text.replace(/[\t\n\v\f\r\u0085\u2028\u2029]/g, ' ').replace(/\p{Cc}/gu, '')
}

/** Draw `item.text` and return its alpha plane with the box metrics in mm. */
export function makeMask(source: AssembleTextItem): MaskImage {
  const item = { ...source, text: writerText(source.text) }
  const canvas = document.createElement('canvas')
  let dpi = MASK_DPI
  for (let attempt = 0; attempt <= BLANK_RETRIES; attempt++) {
    let pxPerMm = dpi / 25.4
    let e = extent(context(canvas), item, pxPerMm)
    // Font metrics scale near-linearly; shrink until the canvas fits.
    while (!fits(e)) {
      dpi *= fitScale(e.pxW, e.pxH) * 0.98
      pxPerMm = dpi / 25.4
      e = extent(context(canvas), item, pxPerMm)
    }
    canvas.width = e.pxW
    canvas.height = e.pxH
    const ctx = context(canvas) // resizing reset the state
    setup(ctx, item, pxPerMm)
    ctx.fillStyle = '#000'
    ctx.fillText(item.text, e.penX, e.baseY)
    const rgba = ctx.getImageData(0, 0, e.pxW, e.pxH).data
    const alpha = new Uint8Array(e.pxW * e.pxH)
    let any = false
    for (let i = 0; i < alpha.length; i++) {
      const a = rgba[i * 4 + 3]
      alpha[i] = a
      if (a !== 0) any = true
    }
    canvas.width = 0
    if (any || !e.inked) {
      // The box maps onto the image exactly: w and the rows below the
      // baseline come from the pixel grid, not from the measured metrics.
      return {
        w: e.pxW / pxPerMm,
        ascent: e.baseY / pxPerMm,
        descent: (e.pxH - e.baseY) / pxPerMm,
        left: e.penX / pxPerMm,
        advance: e.advancePx / pxPerMm,
        px_w: e.pxW,
        px_h: e.pxH,
        alpha,
      }
    }
    // The canvas drew nothing for a string that has ink: try smaller.
    dpi /= 2
  }
  throw new Error(`mask for "${item.text.slice(0, 40)}" drew nothing`)
}

/** True when a cleared canvas reads back as fully transparent. */
function canvasReadsFaithfully(): boolean {
  try {
    const canvas = document.createElement('canvas')
    canvas.width = 16
    canvas.height = 16
    const ctx = context(canvas)
    ctx.clearRect(0, 0, 16, 16)
    const rgba = ctx.getImageData(0, 0, 16, 16).data
    canvas.width = 0
    for (let i = 3; i < rgba.length; i += 4) if (rgba[i] !== 0) return false
    return true
  } catch {
    return false
  }
}

/**
 * A `makeMask` for one build. The first call reads a cleared canvas back; a
 * browser that returns made-up pixels (fingerprint resistance) would give
 * noise or a solid bar for the name, so every mask then fails and the
 * caller keeps the text items.
 */
export function createMaskMaker(): (source: AssembleTextItem) => MaskImage {
  let trusted: boolean | null = null
  return (source) => {
    trusted ??= canvasReadsFaithfully()
    if (!trusted) throw new Error('canvas pixels are not trustworthy')
    return makeMask(source)
  }
}
