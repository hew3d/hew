/**
 * Save PDF page items: what the writer is given must match what the print
 * preview draws (audit ids PDF-2, PDF-5, PDF-6, PDF-10).
 */
import { beforeEach, describe, expect, it, vi } from 'vitest'

const captured = vi.hoisted(() => ({ spec: null as unknown }))
vi.mock('../wasm/pkg/wasm_api.js', () => ({ build_pdf: vi.fn(), pdf_text_plan: vi.fn() }))
vi.mock('./assemblePdf', () => ({
  assemblePdf: vi.fn(async (_deps: unknown, spec: unknown) => {
    captured.spec = spec
    return new Uint8Array()
  }),
}))

import type { TileSpec, PrintLayout } from './layout'
import { arrowheadPath, labelAnchor, type AnnotationOverlay, type LineDrawingData } from './lineArt'
import { checkPage } from '../plugins/printItems'
import { buildPrintPdf, vectorTileToPdfItems, type PdfItem, type PdfSpec } from './pdf'

const tile = {
  modelRect: { x: 0, y: 0, w: 0.1, h: 0.1 },
  imageRectMm: { x: 0, y: 0, w: 100, h: 100 },
  imagePx: { w: 5000, h: 5000 },
} as unknown as TileSpec
const layout = { page: { paper: { w: 200, h: 200 } } } as unknown as PrintLayout
const empty: LineDrawingData = { coords: new Float64Array(0), kinds: new Uint8Array(0), sids: new BigUint64Array(0), bounds: null }
const vectorItems = (annotations: AnnotationOverlay) => vectorTileToPdfItems(empty, tile, 1, { hiddenDashed: false, annotations })
// At 1:1 a model metre is 1000 paper mm, so one paper mm is 0.001 model units.
const PER_MM = 0.001

beforeEach(() => {
  captured.spec = null
  vi.unstubAllGlobals()
})

describe('Save PDF page items', () => {
  it('draws the arrowheads of a dimension', () => {
    const arrows = [{ x: 0.05, y: 0.05, dx: 1, dy: 0, maxLen: 1 }]
    // The wing points the preview draws, in page mm.
    const wings: [number, number][] = []
    arrowheadPath(arrows, PER_MM, (x, y) => {
      wings.push([x * 1000, (0.1 - y) * 1000])
      return ''
    })
    const points = vectorItems({ segments: [], labels: [], arrows })
      .flatMap((i) => (i.kind === 'path' ? i.segs : []))
      .flatMap((s) => [[s[0], s[1]], [s[2], s[3]]])
    for (const [x, y] of wings) {
      expect(points.some(([px, py]) => Math.hypot(px - x, py - y) < 0.05), `wing point ${x},${y}`).toBe(true)
    }
  })

  it('places a radius label where the preview places it, past its leader end', () => {
    const label = { x: 0.05, y: 0.05, text: 'R 25 mm', detached: false, push: { dx: 1, dy: 0 } }
    const at = labelAnchor(label, PER_MM)
    const text = vectorItems({ segments: [], labels: [label], arrows: [] }).find((i) => i.kind === 'text') as Extract<PdfItem, { kind: 'text' }>
    expect(text.x).toBeCloseTo(at.x * 1000, 3)
  })

  it('keeps a radius label that is partly inside the tile', () => {
    // Pushed right from just inside the edge: the centre lands outside.
    const label = { x: 0.095, y: 0.05, text: 'R 25 mm', detached: false, push: { dx: 1, dy: 0 } }
    expect(labelAnchor(label, PER_MM).x).toBeGreaterThan(0.1)
    const texts = (l: typeof label) => vectorItems({ segments: [], labels: [l], arrows: [] }).filter((i) => i.kind === 'text')
    expect(texts(label)).toHaveLength(1)
    // Wholly outside: left out.
    expect(texts({ ...label, x: 0.2 })).toHaveLength(0)
  })

  it('declares a shaded page image at the size its JPEG really has', async () => {
    // The GPU clamped a 5000 px page to 4096: the JPEG is 4096 x 4096.
    // SOI, SOF0 (8 bit, height 4096, width 4096, three components), EOI.
    const jpeg = new Uint8Array([0xff, 0xd8, 0xff, 0xc0, 0x00, 0x11, 8, 0x10, 0x00, 0x10, 0x00, 3, 1, 0x22, 0, 2, 0x11, 1, 3, 0x11, 1, 0xff, 0xd9])
    vi.stubGlobal('createImageBitmap', async () => ({ width: 4096, height: 4096, close: () => {} }))
    await buildPrintPdf({ title: 't', pages: [{ tile, layout, furniture: [], vector: null, raster: new Blob([jpeg], { type: 'image/jpeg' }) }] })
    const image = (captured.spec as PdfSpec).pages[0].items[0]
    expect(image).toMatchObject({ kind: 'jpeg', w: 4096, h: 4096 })
  })

  it('gives the writer well-formed text when a plugin cuts a label through an emoji', async () => {
    const checked = checkPage({ items: [{ kind: 'text', x: 10, y: 10, size: 3, text: 'Shelf \ud83d' }] }, 'a4' as never)
    if (!checked.ok) throw new Error(checked.why)
    await buildPrintPdf({ title: 't', pages: [{ tile, layout, furniture: checked.items, vector: null, raster: null, blank: true }] })
    const texts = (captured.spec as PdfSpec).pages[0].items.flatMap((i) => (i.kind === 'text' ? [i.text] : []))
    expect(texts).toHaveLength(1)
    // A lone surrogate makes the Rust side refuse the whole PDF.
    expect(texts[0]).not.toMatch(/\p{Surrogate}/u)
  })
})
