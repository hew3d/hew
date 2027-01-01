/**
 * The render oracle for the PDF font specs (docs/design/pdf-fonts.md work
 * package F6). It ports the logic of `crates/pdfwrite/tests/support/render.rs`
 * (work package F0), whose control case fixes the threshold:
 *
 *   - the PDF is rasterized by `pdftoppm` at 150 dpi;
 *   - the reference is a Chromium screenshot of the same items, with the
 *     strings set in the same Noto files under `direction: ltr`,
 *     `text-rendering: geometricPrecision`, every length in CSS pixels
 *     scaled by 150/96 at device scale 1 (here: pixels = mm * 150 / 25.4);
 *   - the metric is the mean absolute luma difference per pixel, 0..255.
 *
 * Differences from the Rust harness: the reference is an SVG page laid out
 * from the items the app handed to the PDF writer (read back through
 * `window.__hew_test.print.lastPdfPlan()`), so strings sit where the PDF
 * puts them, and the error is taken per string, over the string's own box
 * grown by one em, not over the whole page (a page is mostly white and would
 * hide a wrong string). The thresholds come from `control.tsv`, never from
 * this file; changing it needs the design session.
 *
 * Chromium: the reference is rendered by Playwright's own Chromium, the
 * headless shell F0's harness also prefers; `HEW_CHROMIUM` overrides both.
 */
import { chromium, type Browser } from '@playwright/test'
import { spawnSync } from 'node:child_process'
import { mkdtempSync, readFileSync, writeFileSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'

const REPO = resolve(dirname(fileURLToPath(import.meta.url)), '../../..')
export const FONTS_DIR = join(REPO, 'app/src/assets/pdf-fonts')
const CONTROL = join(REPO, 'crates/pdfwrite/tests/fixtures/render/control.tsv')

export const DPI = 150
const PX_PER_MM = DPI / 25.4

/** The stack the app's mask canvas and the print page use for LTR locales. */
/** The control page is 150 px tall for a 26 px font: 5.77 em (control.tsv). */
const CONTROL_WINDOW_EM = 150 / (20 * (150 / 96))

const PAGE_STACK = '-apple-system, BlinkMacSystemFont, "Segoe UI", system-ui, sans-serif'

export function oracleRequired(): boolean {
  return process.env.HEW_REQUIRE_PDF_ORACLE === '1'
}

export function havePdftoppm(): boolean {
  const r = spawnSync('pdftoppm', ['-v'])
  return r.error === undefined
}

/** F0's recorded threshold (mean luma error, 0..255) from `control.tsv`. */
export function threshold(): number {
  return controlValue('threshold')
}

/** The pass mark for a mask string set smaller than `belowMm`; `control.tsv` says why it has its own. */
export function maskSmallThreshold(): { belowMm: number; limit: number } {
  return { belowMm: controlValue('mask_small_below_mm'), limit: controlValue('mask_small_threshold') }
}

function controlValue(key: string): number {
  const rows = readFileSync(CONTROL, 'utf8')
    .split('\n')
    .filter((l) => l !== '' && !l.startsWith('#'))
    .map((l) => l.split('\t'))
  const v = rows.find((r) => r[0] === key)?.[1]
  if (v === undefined || !(Number(v) > 0)) throw new Error(`control.tsv has no ${key}`)
  return Number(v)
}

export async function launchReferenceBrowser(): Promise<Browser> {
  const exe = process.env.HEW_CHROMIUM
  return chromium.launch(exe !== undefined && exe !== '' ? { executablePath: exe, args: ['--no-sandbox'] } : { args: ['--no-sandbox'] })
}

/** One page of `pdftoppm -r 150 -png` output. */
export function rasterizePage(pdf: Uint8Array, page: number): Buffer {
  const dir = mkdtempSync(join(tmpdir(), 'hew-pdf-'))
  try {
    const file = join(dir, 'in.pdf')
    writeFileSync(file, pdf)
    const r = spawnSync('pdftoppm', ['-r', String(DPI), '-png', '-f', String(page), '-l', String(page), '-singlefile', file], { maxBuffer: 256 * 1024 * 1024 })
    if (r.status !== 0) throw new Error(`pdftoppm failed: ${r.stderr?.toString() ?? r.error}`)
    return r.stdout
  } finally {
    rmSync(dir, { recursive: true, force: true })
  }
}

export interface Rect {
  x: number
  y: number
  w: number
  h: number
}
export type PlanItem =
  | { kind: 'text'; x: number; y: number; size_mm: number; bold: boolean; text: string; gray: number; align: 'left' | 'center' | 'right'; rotate?: number; builtin?: boolean }
  | { kind: 'path'; segs: number[][]; width_mm: number; dash?: number[]; gray: number; clip?: Rect }
  | { kind: 'rect'; rect: Rect; stroke_mm?: number; fill_gray?: number; gray: number }
  | { kind: string }

export interface PlanPage {
  w_mm: number
  h_mm: number
  items: PlanItem[]
}

/** How a text item is drawn in the reference. */
export type Drawing = 'noto' | 'stack' | 'builtin'

const esc = (s: string): string => s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;')
const f = (n: number): string => n.toFixed(3)
const gray = (g: number): string => {
  const v = Math.round(Math.max(0, Math.min(1, g)) * 255)
  return `rgb(${v},${v},${v})`
}

/** The reference page for `page`, as SVG in an HTML shell. `drawing(i)` says how text item `i` is drawn. */
export function referenceHtml(page: PlanPage, drawing: (i: number) => Drawing): string {
  const W = Math.ceil(page.w_mm * PX_PER_MM)
  const H = Math.ceil(page.h_mm * PX_PER_MM)
  const k = PX_PER_MM
  const body: string[] = []
  let clips = 0
  const defs: string[] = []
  page.items.forEach((it, i) => {
    if (it.kind === 'path') {
      const p = it as Extract<PlanItem, { kind: 'path' }>
      const d = p.segs.map((s) => `M${f(s[0] * k)} ${f(s[1] * k)}L${f(s[2] * k)} ${f(s[3] * k)}`).join('')
      let clip = ''
      if (p.clip !== undefined) {
        const id = `c${clips++}`
        defs.push(`<clipPath id="${id}"><rect x="${f(p.clip.x * k)}" y="${f(p.clip.y * k)}" width="${f(p.clip.w * k)}" height="${f(p.clip.h * k)}"/></clipPath>`)
        clip = ` clip-path="url(#${id})"`
      }
      const dash = p.dash !== undefined && p.dash.length > 0 ? ` stroke-dasharray="${p.dash.map((v) => f(v * k)).join(' ')}"` : ''
      body.push(`<path d="${d}" fill="none" stroke="${gray(p.gray)}" stroke-width="${f(p.width_mm * k)}"${dash}${clip}/>`)
    } else if (it.kind === 'rect') {
      const r = it as Extract<PlanItem, { kind: 'rect' }>
      const fill = r.fill_gray !== undefined ? gray(r.fill_gray) : 'none'
      const stroke = r.stroke_mm !== undefined && r.stroke_mm > 0 ? ` stroke="${gray(r.gray)}" stroke-width="${f(r.stroke_mm * k)}"` : ''
      body.push(`<rect x="${f(r.rect.x * k)}" y="${f(r.rect.y * k)}" width="${f(r.rect.w * k)}" height="${f(r.rect.h * k)}" fill="${fill}"${stroke}/>`)
    } else if (it.kind === 'text') {
      const t = it as Extract<PlanItem, { kind: 'text' }>
      const mode = drawing(i)
      const anchor = t.align === 'center' ? 'middle' : t.align === 'right' ? 'end' : 'start'
      const family = mode === 'noto' ? 'HewNoto, HewNotoArabic' : mode === 'stack' ? PAGE_STACK : 'Helvetica, Arial, "Liberation Sans", sans-serif'
      const weight = t.bold ? (mode === 'stack' ? 600 : 700) : 400
      const rot = t.rotate !== undefined && t.rotate !== 0 ? ` transform="rotate(${t.rotate} ${f(t.x * k)} ${f(t.y * k)})"` : ''
      body.push(
        `<text data-i="${i}" data-mode="${mode}" x="${f(t.x * k)}" y="${f(t.y * k)}" font-size="${f(t.size_mm * k)}" font-family='${family}' font-weight="${weight}" text-anchor="${anchor}" fill="${gray(t.gray)}"${rot}>${esc(t.text)}</text>`,
      )
    }
  })
  return `<!doctype html><meta charset="utf-8"><style>
@font-face{font-family:HewNoto;font-weight:400;src:url(/fonts/noto-sans/NotoSans-Regular.ttf)}
@font-face{font-family:HewNoto;font-weight:700;src:url(/fonts/noto-sans/NotoSans-Bold.ttf)}
@font-face{font-family:HewNotoArabic;font-weight:400;src:url(/fonts/noto-sans-arabic/NotoSansArabic-Regular.ttf)}
@font-face{font-family:HewNotoArabic;font-weight:700;src:url(/fonts/noto-sans-arabic/NotoSansArabic-Bold.ttf)}
html,body{margin:0;background:#fff}
svg{display:block}
text{direction:ltr;text-rendering:geometricPrecision;white-space:pre}
</style><svg xmlns="http://www.w3.org/2000/svg" width="${W}" height="${H}"><defs>${defs.join('')}</defs>${body.join('')}</svg>`
}

export interface ItemError {
  index: number
  text: string
  mode: Drawing
  error: number
  /** Pixels darker than mid-gray inside the window, in the PDF raster and in the reference: a string that drew nothing in both would score zero. */
  inkPdf: number
  inkRef: number
  crop: Rect
}

/**
 * Render the reference for `page`, compare it with the pdftoppm raster
 * `ppm` (a PNG) string by string, and return one error per text item for
 * which `drawing` is not `builtin`.
 */
export async function compareStrings(browser: Browser, page: PlanPage, pdfPng: Buffer, drawing: (i: number) => Drawing): Promise<{ errors: ItemError[]; refPng: Buffer }> {
  const ctx = await browser.newContext({ deviceScaleFactor: 1, viewport: { width: Math.ceil(page.w_mm * PX_PER_MM), height: Math.ceil(page.h_mm * PX_PER_MM) } })
  try {
    const p = await ctx.newPage()
    const html = referenceHtml(page, drawing)
    await p.route('http://hew-reference.test/**', async (route) => {
      const u = new URL(route.request().url())
      if (u.pathname === '/ref.html') return route.fulfill({ contentType: 'text/html', body: html })
      if (u.pathname.startsWith('/fonts/')) return route.fulfill({ contentType: 'font/ttf', body: readFileSync(join(FONTS_DIR, u.pathname.slice('/fonts/'.length))) })
      return route.fulfill({ status: 404, body: '' })
    })
    await p.goto('http://hew-reference.test/ref.html')
    await p.evaluate(() => document.fonts.ready.then(() => undefined))
    const boxes = await p.evaluate(() =>
      Array.from(document.querySelectorAll('text')).map((t) => {
        const r = t.getBoundingClientRect()
        return { i: Number(t.getAttribute('data-i')), mode: t.getAttribute('data-mode') ?? '', size: parseFloat(t.getAttribute('font-size') ?? '0'), x: r.x, y: r.y, w: r.width, h: r.height }
      }),
    )
    const refPng = await p.screenshot({ type: 'png', fullPage: false })
    // Standard-14 text ("HEW", the numbers) is drawn by poppler in whatever
    // font it substitutes for Helvetica, so no reference can match it: its
    // box, grown a little, is left out of every comparison on both sides.
    const ignore = boxes.filter((b) => b.mode === 'builtin').map((b) => ({ x0: b.x - 2, y0: b.y - 2, x1: b.x + b.w + 2, y1: b.y + b.h + 2 }))
    // The same goes for ink that is not text: rules, borders and drawing
    // lines are antialiased differently by poppler and Chromium (a 0.2 mm
    // rule is one pixel of gray either way, its row differs), and it is not
    // what this check is about. Their strokes, thickened by a few pixels,
    // are left out as well.
    const lines = page.items.flatMap((it) => {
      if (it.kind === 'path') {
        const q = it as Extract<PlanItem, { kind: 'path' }>
        return [{ segs: q.segs.map((s) => s.map((v) => v * PX_PER_MM)), w: q.width_mm * PX_PER_MM, fill: null as null | [number, number, number, number] }]
      }
      if (it.kind === 'rect') {
        const r = (it as Extract<PlanItem, { kind: 'rect' }>).rect
        const q = it as Extract<PlanItem, { kind: 'rect' }>
        const [x, y, w, h] = [r.x * PX_PER_MM, r.y * PX_PER_MM, r.w * PX_PER_MM, r.h * PX_PER_MM]
        return [{ segs: [[x, y, x + w, y], [x + w, y, x + w, y + h], [x + w, y + h, x, y + h], [x, y + h, x, y]], w: (q.stroke_mm ?? 0) * PX_PER_MM, fill: q.fill_gray !== undefined ? ([x, y, w, h] as [number, number, number, number]) : null }]
      }
      return []
    })
    const specs = boxes
      .filter((b) => b.mode !== 'builtin')
      .map((b) => {
        // The window is the string's box grown by one em along the line and
        // to at least the control's proportion across it: the control string
        // is 26 px of ink height in a 150 px page (5.77 em), and a window
        // tighter than that holds a larger share of ink, so the same
        // antialiasing residue reads as a larger error. A rotated string's
        // line runs down the page; its box is grown the same way.
        const em = b.size
        const across = Math.max(em, (CONTROL_WINDOW_EM * em - Math.min(b.w, b.h)) / 2)
        const tall = b.h > b.w // a quarter-turned run
        const padX = tall ? across : em
        const padY = tall ? em : across
        return { i: b.i, mode: b.mode, crop: { x: Math.floor(b.x - padX), y: Math.floor(b.y - padY), w: Math.ceil(b.w + 2 * padX), h: Math.ceil(b.h + 2 * padY) } }
      })
    const errors = await p.evaluate(
      async ({ a, b, specs, ignore, lines }) => {
        const load = async (b64: string): Promise<ImageData> => {
          const bytes = Uint8Array.from(atob(b64), (c) => c.charCodeAt(0))
          const bmp = await createImageBitmap(new Blob([bytes], { type: 'image/png' }))
          const c = document.createElement('canvas')
          c.width = bmp.width
          c.height = bmp.height
          const g = c.getContext('2d', { willReadFrequently: true })!
          g.drawImage(bmp, 0, 0)
          return g.getImageData(0, 0, bmp.width, bmp.height)
        }
        const A = await load(a)
        const B = await load(b)
        const mask = document.createElement('canvas')
        mask.width = A.width
        mask.height = A.height
        const m = mask.getContext('2d', { willReadFrequently: true })!
        m.strokeStyle = '#000'
        m.fillStyle = '#000'
        for (const l of lines) {
          m.lineWidth = l.w + 4
          if (l.fill !== null) m.fillRect(l.fill[0] - 2, l.fill[1] - 2, l.fill[2] + 4, l.fill[3] + 4)
          m.beginPath()
          for (const s of l.segs) {
            m.moveTo(s[0], s[1])
            m.lineTo(s[2], s[3])
          }
          m.stroke()
        }
        const skip = m.getImageData(0, 0, A.width, A.height).data
        const luma = (d: ImageData, i: number): number => Math.round(0.299 * d.data[i] + 0.587 * d.data[i + 1] + 0.114 * d.data[i + 2])
        return specs.map((s) => {
          const x0 = Math.max(0, s.crop.x)
          const y0 = Math.max(0, s.crop.y)
          const x1 = Math.min(s.crop.x + s.crop.w, A.width, B.width)
          const y1 = Math.min(s.crop.y + s.crop.h, A.height, B.height)
          let sum = 0
          let n = 0
          let inkA = 0
          let inkB = 0
          for (let y = y0; y < y1; y++) {
            for (let x = x0; x < x1; x++) {
              if (skip[(y * A.width + x) * 4 + 3] > 0 || ignore.some((r) => x >= r.x0 && x <= r.x1 && y >= r.y0 && y <= r.y1)) continue
              const la = luma(A, (y * A.width + x) * 4)
              const lb = luma(B, (y * B.width + x) * 4)
              sum += Math.abs(la - lb)
              if (la < 128) inkA++
              if (lb < 128) inkB++
              n++
            }
          }
          return { i: s.i, mode: s.mode, error: n === 0 ? Number.NaN : sum / n, inkA, inkB }
        })
      },
      { a: pdfPng.toString('base64'), b: refPng.toString('base64'), specs, ignore, lines },
    )
    if (process.env.HEW_PDF_ORACLE_DUMP !== undefined) {
      writeFileSync(join(process.env.HEW_PDF_ORACLE_DUMP, `ref-${page.items.length}-${boxes.length}.png`), refPng)
      writeFileSync(join(process.env.HEW_PDF_ORACLE_DUMP, `pdf-${page.items.length}-${boxes.length}.png`), pdfPng)
    }
    return {
      refPng,
      errors: errors.map((e, k) => ({
        index: e.i,
        text: (page.items[e.i] as { text: string }).text,
        mode: e.mode as Drawing,
        error: e.error,
        inkPdf: e.inkA,
        inkRef: e.inkB,
        crop: specs[k].crop,
      })),
    }
  } finally {
    await ctx.close()
  }
}
