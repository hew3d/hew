/* oxlint-disable lingui/no-unlocalized-strings -- plugin print checks; English console text only. */
/**
 * The check on one `page` result of a plugin print command
 * (docs/design/plugins/impl/M5-PLAN.md D19, D20). Every result is checked
 * before anything is drawn: a set with a page over a limit is unavailable,
 * and the caller names the page and the plugin in the console line. The
 * conversion is pure: `line`, plain `rect` and `text` become the existing
 * furniture kinds, and `path` and a filled `rect` become `shape`.
 */
import type { FurnitureItem, FurnitureRole, ShapeOp } from '../print/furniture'
import type { PaperSize } from '../print/paper'
import { cleanText } from './pluginText'

/**
 * The ok result: `cuts` names each text item cut to the limit (one line per
 * cut, with its item index). A refusal's `code` names its reason in words of
 * the host's own (never the plugin's), so a caller can key a console limit on it.
 */
export type CheckedPage = { ok: true; items: FurnitureItem[]; images: Uint8Array[]; cuts: string[] } | { ok: false; why: string; code: string }

const MAX_JSON = 900_000
const MAX_ITEMS = 2000
const MAX_TEXT = 200
const MAX_PATH_CHARS = 16_384
const MAX_SEGMENTS = 2000
const MAX_DASH = 8
const MAX_PNG_CHARS = 262_144
const MAX_PNG_PIXELS = 1_000_000
const MAX_IMAGES = 8
const DEFAULT_WIDTH = 0.2
/** A coordinate or length past this many mm is clamped to it; the paper clips it (D19). */
const LIMIT_MM = 1e6
/** A dash entry under this (`tol::MAKING`) is no length. */
const DASH_MIN_MM = 0.01
const PLUGIN: FurnitureRole = 'plugin'
const PNG_SIGNATURE = [137, 80, 78, 71, 13, 10, 26, 10]
const NUMBER_AT = /[+-]?(?:\d+\.?\d*|\.\d+)(?:[eE][+-]?\d+)?/y
const SEPARATOR = /[\s,]/
const KEYS: Record<string, readonly string[]> = {
  line: ['kind', 'x1', 'y1', 'x2', 'y2', 'width', 'gray', 'dash'],
  rect: ['kind', 'x', 'y', 'w', 'h', 'fill', 'stroke', 'width'],
  text: ['kind', 'x', 'y', 'size', 'text', 'gray', 'bold', 'align', 'rotate'],
  path: ['kind', 'd', 'fill', 'stroke', 'width'],
  image: ['kind', 'x', 'y', 'w', 'h', 'png'],
}

type Rec = Record<string, unknown>

/** A limit or a shape the host refuses; caught at the top and turned into `why` and `code`. */
class Refused extends Error {
  constructor(
    message: string,
    readonly code: string,
  ) {
    super(message)
  }
}

function refuse(message: string, code = 'shape'): never {
  throw new Refused(message, code)
}

/** Checks one `page` result: `{ items: [...] }`, every item and its limits. */
export function checkPage(result: unknown, _paper: PaperSize): CheckedPage {
  try {
    return convertPage(result)
  } catch (e) {
    if (e instanceof Refused) return { ok: false, why: e.message, code: e.code }
    throw e
  }
}

function convertPage(result: unknown): CheckedPage {
  if (!isRecord(result) || !Array.isArray(result.items)) refuse('the page result must be an object with an items array', 'result')
  noExtra(result, ['items'], 'the page result')
  const json = jsonOf(result)
  if (json.length > MAX_JSON) refuse(`the page result is ${thousands(json.length)} characters of JSON; the limit is 900,000`, 'json')
  const raw = result.items as unknown[]
  if (raw.length > MAX_ITEMS) refuse(`too many items: the limit is 2,000 per page, this page has ${thousands(raw.length)}`, 'items')
  const items: FurnitureItem[] = []
  const images: Uint8Array[] = []
  const cuts: string[] = []
  for (let i = 0; i < raw.length; i++) {
    try {
      const item = convertItem(raw[i], images, cuts, i)
      if (item !== null) items.push(item)
    } catch (e) {
      if (e instanceof Refused) refuse(`item ${i}: ${e.message}`, e.code)
      throw e
    }
  }
  return { ok: true, items, images, cuts }
}

function jsonOf(result: unknown): string {
  try {
    return JSON.stringify(result)
  } catch {
    return refuse('the page result is not plain JSON', 'json')
  }
}

/** One item, or null for one that draws nothing (an empty text, a zero-size rect). */
function convertItem(raw: unknown, images: Uint8Array[], cuts: string[], index: number): FurnitureItem | null {
  if (!isRecord(raw)) refuse('the item is not an object', 'item')
  const keys = typeof raw.kind === 'string' && Object.prototype.hasOwnProperty.call(KEYS, raw.kind) ? KEYS[raw.kind] : undefined
  if (keys !== undefined) noExtra(raw, keys, `a ${raw.kind as string} item`)
  switch (raw.kind) {
    case 'line':
      return line(raw)
    case 'text':
      return text(raw, index, cuts)
    case 'rect':
      return rect(raw)
    case 'path':
      return path(raw)
    case 'image':
      return image(raw, images)
    default:
      return refuse(`unknown kind ${JSON.stringify(raw.kind)}`, 'kind')
  }
}

function line(o: Rec): FurnitureItem {
  const x1 = coord(o, 'x1')
  const y1 = coord(o, 'y1')
  const x2 = coord(o, 'x2')
  const y2 = coord(o, 'y2')
  const widthMm = width(o, true)
  const dash = dashOf(o.dash)
  return { kind: 'line', x1, y1, x2, y2, widthMm, gray: gray(o, 'gray') ?? 0, ...(dash !== undefined ? { dash } : {}), role: PLUGIN }
}

function text(o: Rec, index: number, cuts: string[]): FurnitureItem | null {
  const x = coord(o, 'x')
  const y = coord(o, 'y')
  const size = num(o, 'size')
  if (size < 1 || size > 100) refuse('size must be 1 to 100 mm', 'size')
  if (typeof o.text !== 'string') refuse('text must be a string', 'text')
  const whole = cleanText(o.text, Number.MAX_SAFE_INTEGER)
  // Over the limit after cleaning: cut to it with cleanText's ellipsis, and say so in `cuts`.
  const clean = [...whole].length > MAX_TEXT ? cleanText(o.text, MAX_TEXT) : whole
  if (clean !== whole) cuts.push(`item ${index}: text cut to ${MAX_TEXT} characters`)
  const align = alignOf(o.align)
  if (o.bold !== undefined && typeof o.bold !== 'boolean') refuse('bold must be true or false', 'bold')
  // Nothing left to draw after cleaning: dropped, not refused.
  if (clean === '') return null
  const rotate = o.rotate === undefined ? undefined : num(o, 'rotate')
  return {
    kind: 'text',
    x,
    y,
    sizeMm: size,
    text: clean,
    gray: gray(o, 'gray') ?? 0,
    align,
    ...(o.bold === true ? { bold: true } : {}),
    ...(rotate !== undefined ? { rotate } : {}),
    role: PLUGIN,
  }
}

function rect(o: Rec): FurnitureItem | null {
  // The two ends of each side are clamped, not the origin and the length, so a box that
  // straddles the limit keeps the part that is on the page.
  const [x, w] = extent(num(o, 'x'), num(o, 'w'))
  const [y, h] = extent(num(o, 'y'), num(o, 'h'))
  if (w === 0 || h === 0) return null
  const fill = gray(o, 'fill')
  const stroke = gray(o, 'stroke')
  const widthMm = width(o, false)
  if (fill !== undefined) {
    // A filled rect is a shape, so its fill and stroke go through the same writer as a path.
    return {
      kind: 'shape',
      ops: [
        ['M', x, y],
        ['L', clampMm(x + w), y],
        ['L', clampMm(x + w), clampMm(y + h)],
        ['L', x, clampMm(y + h)],
        ['Z'],
      ],
      fillGray: fill,
      ...(stroke !== undefined ? { strokeGray: stroke } : {}),
      widthMm,
      role: PLUGIN,
    }
  }
  // Unfilled: stroked at its gray, or black when it has no paint at all.
  return { kind: 'rect', x, y, w, h, strokeMm: widthMm, gray: stroke ?? 0, role: PLUGIN }
}

function path(o: Rec): FurnitureItem {
  if (typeof o.d !== 'string') refuse('d must be a string', 'path')
  const d = o.d
  if (d.length > MAX_PATH_CHARS) refuse('path data is over 16,384 characters', 'path')
  const ops = parsePath(d)
  const fill = gray(o, 'fill')
  const stroke = gray(o, 'stroke')
  const widthMm = width(o, false)
  // Neither paint given: stroked black, as the design says.
  const strokeGray = stroke !== undefined ? stroke : fill === undefined ? 0 : undefined
  return {
    kind: 'shape',
    ops,
    ...(fill !== undefined ? { fillGray: fill } : {}),
    ...(strokeGray !== undefined ? { strokeGray } : {}),
    widthMm,
    role: PLUGIN,
  }
}

/**
 * SVG path data limited to M L H V C Q Z and their lowercase forms, made
 * absolute. Q becomes the exact cubic. A failure names the first character
 * that cannot continue the data; data that ends early names the length.
 */
function parsePath(d: string): ShapeOp[] {
  const n = d.length
  const ops: ShapeOp[] = []
  let p = 0
  let cx = 0
  let cy = 0
  let sx = 0
  let sy = 0
  let segments = 0
  let cmd: string | null = null

  const fail = (at: number): never => refuse(`path data cannot continue at position ${at}`, 'path')
  // Every number and every sum is finite, or the path is refused; what is
  // written is clamped to the limit (the current point is kept exact).
  const finite = (v: number): number => (Number.isFinite(v) ? v : refuse('path data has a number that is not finite', 'path'))
  const out = (v: number): number => clampMm(finite(v))
  const skip = (): void => {
    while (p < n && SEPARATOR.test(d[p])) p++
  }
  const numbers = (count: number): number[] => {
    const out: number[] = []
    for (let k = 0; k < count; k++) {
      skip()
      if (p >= n) return fail(n)
      NUMBER_AT.lastIndex = p
      const m = NUMBER_AT.exec(d)
      if (m === null) return fail(p)
      out.push(finite(Number(m[0])))
      p += m[0].length
    }
    return out
  }

  skip()
  // Empty or blank data draws nothing.
  if (p >= n) return ops
  if (d[p] !== 'M' && d[p] !== 'm') fail(p)

  for (;;) {
    skip()
    if (p >= n) break
    const ch = d[p]
    if (/[A-Za-z]/.test(ch)) {
      if (!'MLHVCQZmlhvcqz'.includes(ch)) fail(p)
      p++
      if (ch === 'Z' || ch === 'z') {
        segments = countSegment(segments)
        ops.push(['Z'])
        cx = sx
        cy = sy
        cmd = null
        continue
      }
      cmd = ch
    } else if (/[0-9+\-.]/.test(ch)) {
      // A number with no letter repeats the last command; after a moveto the repeat is a lineto.
      if (cmd === null) fail(p)
      if (cmd === 'M') cmd = 'L'
      if (cmd === 'm') cmd = 'l'
    } else {
      fail(p)
    }
    const command: string = cmd as string
    const rel = command === command.toLowerCase()
    const X = (v: number): number => finite(rel ? cx + v : v)
    const Y = (v: number): number => finite(rel ? cy + v : v)
    const upper = command.toUpperCase()
    const count = upper === 'H' || upper === 'V' ? 1 : upper === 'C' ? 6 : upper === 'Q' ? 4 : 2
    const a = numbers(count)
    segments = countSegment(segments)
    switch (upper) {
      case 'M': {
        const x = X(a[0])
        const y = Y(a[1])
        ops.push(['M', out(x), out(y)])
        cx = x
        cy = y
        sx = x
        sy = y
        break
      }
      case 'L': {
        const x = X(a[0])
        const y = Y(a[1])
        ops.push(['L', out(x), out(y)])
        cx = x
        cy = y
        break
      }
      case 'H': {
        const x = finite(rel ? cx + a[0] : a[0])
        ops.push(['L', out(x), out(cy)])
        cx = x
        break
      }
      case 'V': {
        const y = finite(rel ? cy + a[0] : a[0])
        ops.push(['L', out(cx), out(y)])
        cy = y
        break
      }
      case 'C': {
        const x = X(a[4])
        const y = Y(a[5])
        ops.push(['C', out(X(a[0])), out(Y(a[1])), out(X(a[2])), out(Y(a[3])), out(x), out(y)])
        cx = x
        cy = y
        break
      }
      case 'Q': {
        // The exact cubic: each control point is two thirds of the way from its end to the quadratic's control.
        const qx = X(a[0])
        const qy = Y(a[1])
        const x = X(a[2])
        const y = Y(a[3])
        ops.push(['C', out(cx + (2 / 3) * (qx - cx)), out(cy + (2 / 3) * (qy - cy)), out(x + (2 / 3) * (qx - x)), out(y + (2 / 3) * (qy - y)), out(x), out(y)])
        cx = x
        cy = y
        break
      }
    }
  }
  return ops
}

function countSegment(segments: number): number {
  if (segments + 1 > MAX_SEGMENTS) refuse('path has more than 2,000 segments', 'path')
  return segments + 1
}

function image(o: Rec, images: Uint8Array[]): FurnitureItem {
  const [x, w0] = extent(num(o, 'x'), positive(o, 'w'))
  const [y, h0] = extent(num(o, 'y'), positive(o, 'h'))
  // Wholly past the limit the box collapses; it is off the page either way, but keeps a length.
  const w = w0 > 0 ? w0 : clampMm(positive(o, 'w'))
  const h = h0 > 0 ? h0 : clampMm(positive(o, 'h'))
  if (typeof o.png !== 'string') refuse('png must be base64 PNG data', 'png')
  if (images.length >= MAX_IMAGES) refuse('a page has at most 8 images', 'images')
  if (o.png.length > MAX_PNG_CHARS) refuse('png is over 262,144 characters of base64', 'png')
  const bytes = decodeBase64(o.png)
  const size = pngSize(bytes)
  if (size.w * size.h > MAX_PNG_PIXELS) refuse(`image is over 1,000,000 pixels (${size.w} x ${size.h})`, 'png')
  images.push(bytes)
  return { kind: 'image', x, y, w, h, image: images.length - 1, role: PLUGIN }
}

/** Width times height from the IHDR of PNG bytes `checkPage` accepted. */
export function pngPixels(bytes: Uint8Array): number {
  const dv = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength)
  return dv.getUint32(16) * dv.getUint32(20)
}

/** The PNG's width and height from its IHDR; nothing else is read or decoded. */
function pngSize(bytes: Uint8Array): { w: number; h: number } {
  if (bytes.length < 24) refuse('png is too short to be a PNG', 'png')
  for (let i = 0; i < PNG_SIGNATURE.length; i++) {
    if (bytes[i] !== PNG_SIGNATURE[i]) refuse('png has a wrong signature', 'png')
  }
  if (String.fromCharCode(bytes[12], bytes[13], bytes[14], bytes[15]) !== 'IHDR') refuse('png has no IHDR header', 'png')
  const dv = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength)
  const w = dv.getUint32(16)
  const h = dv.getUint32(20)
  if (w === 0 || h === 0) refuse('png header has zero width or height', 'png')
  return { w, h }
}

function decodeBase64(s: string): Uint8Array {
  let bin: string
  try {
    bin = atob(s)
  } catch {
    return refuse('png is not base64 PNG data', 'png')
  }
  const out = new Uint8Array(bin.length)
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i)
  return out
}

function num(o: Rec, key: string): number {
  const v = o[key]
  if (typeof v !== 'number' || !Number.isFinite(v)) refuse(`${key} must be a finite number`, 'number')
  return v
}

/** A coordinate or length: finite, then clamped to the limit so preview and PDF clip it alike. */
function coord(o: Rec, key: string): number {
  return clampMm(num(o, key))
}

/** An origin and a signed length as a clamped origin and a non-negative length, from the clamped ends. */
function extent(origin: number, length: number): [number, number] {
  const a = clampMm(origin)
  const b = clampMm(origin + length)
  return [Math.min(a, b), Math.abs(b - a)]
}

function clampMm(v: number): number {
  return Math.min(LIMIT_MM, Math.max(-LIMIT_MM, v))
}

/** Refuses a key the item's kind does not have (D19; ruling A1 Q6: unknown keys are hard). */
function noExtra(o: Rec, keys: readonly string[], what: string): void {
  const extra = Object.keys(o).find((k) => !keys.includes(k))
  if (extra !== undefined) refuse(`${what} has an unknown key ${JSON.stringify(extra)}`, 'key')
}

function gray(o: Rec, key: string): number | undefined {
  if (o[key] === undefined) return undefined
  return Math.min(1, Math.max(0, num(o, key)))
}

function width(o: Rec, required: boolean): number {
  if (!required && o.width === undefined) return DEFAULT_WIDTH
  const v = num(o, 'width')
  if (v < 0.05 || v > 20) refuse('width must be 0.05 to 20 mm', 'width')
  return v
}

function positive(o: Rec, key: string): number {
  const v = num(o, key)
  if (v <= 0) refuse(`${key} must be more than zero`, 'number')
  return v
}

function dashOf(v: unknown): number[] | undefined {
  if (v === undefined) return undefined
  if (!Array.isArray(v)) refuse('dash must be a list of numbers', 'dash')
  if (v.length > MAX_DASH) refuse('dash has more than 8 numbers', 'dash')
  for (const x of v) {
    if (typeof x !== 'number' || !Number.isFinite(x)) refuse('dash must hold finite numbers', 'dash')
    if (x < 0) refuse('dash entries must not be negative', 'dash')
  }
  const dash = (v as number[]).map(clampMm)
  // No dash entry of a real length (0.01 mm, tol::MAKING): a solid line, as the PDF writer draws it.
  if (!dash.some((x) => x >= DASH_MIN_MM)) return undefined
  return dash
}

function alignOf(v: unknown): 'left' | 'center' | 'right' {
  if (v === undefined || v === 'left') return 'left'
  if (v === 'center' || v === 'right') return v
  return refuse('align must be left, center or right', 'align')
}

function isRecord(v: unknown): v is Rec {
  return typeof v === 'object' && v !== null && !Array.isArray(v)
}

function thousands(n: number): string {
  return String(n).replace(/\B(?=(\d{3})+(?!\d))/g, ',')
}
