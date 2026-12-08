/* oxlint-disable lingui/no-unlocalized-strings -- test data */
/**
 * Executable spec (work package W3a, docs/design/plugins/impl/M5-PLAN.md
 * D20, D21): `furnitureToPdfItems` for the `shape` and `image` furniture
 * kinds. (The DOM side is pluginFurniture.test.tsx; this file runs in the
 * node environment because `pdf.ts` imports the wasm package, which a jsdom
 * run cannot resolve.)
 *
 * - `furnitureToPdfItems(items, rgb?, blobs?)`: `rgb` is the page's decoded
 *   images (`{ data, w, h }`, raw RGB rows, alpha already flattened onto
 *   white); an `image` item appends its `data` to `blobs` and emits an `rgb`
 *   item whose `data` is that blob index.
 * - PDF `shape` item: `{ kind: 'shape', ops, fill?, stroke?, width_mm }`
 *   (gray values 0..1); ops are the furniture `ShapeOp`s unchanged.
 * - Items that reach past the page are kept whole: the PDF page box clips.
 * - An unknown `kind` throws (the exhaustive `never` check, A5).
 */
import { describe, expect, it, vi } from 'vitest'

vi.mock('../wasm/pkg/wasm_api.js', () => ({ build_pdf: vi.fn(), pdf_text_plan: vi.fn() }))

import type { FurnitureItem } from './furniture'
import { flattenAlpha, furnitureToPdfItems } from './pdf'

const asItems = (items: unknown[]): FurnitureItem[] => items as FurnitureItem[]

const SHAPE = {
  kind: 'shape',
  ops: [['M', 10, 10], ['L', 20, 10], ['C', 25, 10, 30, 15, 30, 20], ['L', 10, 20], ['Z']],
  fillGray: 0.5,
  strokeGray: 0.1,
  widthMm: 0.4,
  role: 'plugin',
}

describe('clipping at the page edge', () => {
  it('furnitureToPdfItems keeps items that reach past the page whole (the page box clips)', () => {
    const out = furnitureToPdfItems(asItems([{ ...SHAPE, ops: [['M', -50, -50], ['L', 500, 500], ['Z']] }]))
    expect(out).toHaveLength(1)
    expect(out[0]).toMatchObject({ kind: 'shape', ops: [['M', -50, -50], ['L', 500, 500], ['Z']] })
  })
})

describe('furnitureToPdfItems: shape and image', () => {
  it('maps a shape to a PDF shape item', () => {
    expect(furnitureToPdfItems(asItems([SHAPE]))).toEqual([
      { kind: 'shape', ops: SHAPE.ops, fill: 0.5, stroke: 0.1, width_mm: 0.4 },
    ])
  })

  it('leaves out a missing fill or stroke and keeps gray 0', () => {
    const [a] = furnitureToPdfItems(asItems([{ ...SHAPE, strokeGray: undefined }])) as Record<string, unknown>[]
    expect(a.fill).toBe(0.5)
    expect(a.stroke).toBeUndefined()
    const [b] = furnitureToPdfItems(asItems([{ ...SHAPE, fillGray: 0, strokeGray: 0 }])) as Record<string, unknown>[]
    expect(b.fill).toBe(0)
    expect(b.stroke).toBe(0)
  })

  it('turns an image into an rgb item over a new blob', () => {
    const blobs: Uint8Array[] = [new Uint8Array([9]), new Uint8Array([8])]
    const rgb = [
      { data: new Uint8Array(12), w: 2, h: 2 },
      { data: new Uint8Array([1, 2, 3]), w: 1, h: 1 },
    ]
    const out = furnitureToPdfItems(asItems([{ kind: 'image', x: 10, y: 20, w: 30, h: 40, image: 1, role: 'plugin' }]), rgb, blobs)
    expect(out).toEqual([{ kind: 'rgb', data: 2, w: 1, h: 1, rect: { x: 10, y: 20, w: 30, h: 40 } }])
    expect(blobs).toHaveLength(3)
    expect(Array.from(blobs[2])).toEqual([1, 2, 3])
  })

  it('gives two images two blobs, in item order', () => {
    const blobs: Uint8Array[] = []
    const rgb = [
      { data: new Uint8Array([1, 1, 1]), w: 1, h: 1 },
      { data: new Uint8Array([2, 2, 2]), w: 1, h: 1 },
    ]
    const img = (image: number) => ({ kind: 'image', x: 0, y: 0, w: 5, h: 5, image, role: 'plugin' })
    const out = furnitureToPdfItems(asItems([img(1), img(0)]), rgb, blobs)
    expect(out.map((i) => (i.kind === 'rgb' ? i.data : -1))).toEqual([0, 1])
    expect(blobs.map((b) => b[0])).toEqual([2, 1])
  })

  it('one image drawn by two items is one blob (review M04)', () => {
    const blobs: Uint8Array[] = []
    const rgb = [{ data: new Uint8Array([7, 7, 7]), w: 1, h: 1 }]
    const img = (x: number) => ({ kind: 'image', x, y: 0, w: 5, h: 5, image: 0, role: 'plugin' })
    const out = furnitureToPdfItems(asItems([img(0), img(10)]), rgb, blobs)
    expect(blobs).toHaveLength(1)
    expect(out.map((i) => (i.kind === 'rgb' ? i.data : -1))).toEqual([0, 0])
  })

  it('one decoded image shared by two pages is one blob when the pages share the seen map', () => {
    const blobs: Uint8Array[] = []
    const seen = new Map<Uint8Array, number>()
    const one = { data: new Uint8Array([5, 5, 5]), w: 1, h: 1 }
    const img = { kind: 'image', x: 0, y: 0, w: 5, h: 5, image: 0, role: 'plugin' }
    const a = furnitureToPdfItems(asItems([img]), [one], blobs, seen)
    const b = furnitureToPdfItems(asItems([img]), [one], blobs, seen)
    expect(blobs).toHaveLength(1)
    expect([a[0], b[0]].map((i) => (i.kind === 'rgb' ? i.data : -1))).toEqual([0, 0])
  })

  it('maps plugin line, rect and text like Hew furniture, with no builtin flag', () => {
    const out = furnitureToPdfItems(
      asItems([
        { kind: 'line', x1: 0, y1: 1, x2: 2, y2: 3, widthMm: 0.5, gray: 0.2, dash: [2, 1], role: 'plugin' },
        { kind: 'rect', x: 1, y: 2, w: 3, h: 4, strokeMm: 0.3, gray: 0.1, role: 'plugin' },
        { kind: 'text', x: 5, y: 6, sizeMm: 3, text: 'T', gray: 0, align: 'center', role: 'plugin' },
      ]),
    )
    expect(out[0]).toEqual({ kind: 'path', segs: [[0, 1, 2, 3]], width_mm: 0.5, dash: [2, 1], gray: 0.2 })
    expect(out[1]).toMatchObject({ kind: 'rect', rect: { x: 1, y: 2, w: 3, h: 4 }, stroke_mm: 0.3, gray: 0.1 })
    expect(out[2]).toMatchObject({ kind: 'text', text: 'T', size_mm: 3, align: 'center' })
    expect((out[2] as { builtin?: boolean }).builtin).toBeUndefined()
  })

  it('throws on a kind it does not know (exhaustive never check)', () => {
    expect(() => furnitureToPdfItems(asItems([{ kind: 'bogus', role: 'plugin' }]))).toThrow()
  })
})

describe('furnitureToPdfItems: an image it cannot draw', () => {
  const img = (image: number) => ({ kind: 'image', x: 0, y: 0, w: 5, h: 5, image, role: 'plugin' })
  it('skips an index the rgb list does not have, and adds no blob', () => {
    const blobs: Uint8Array[] = []
    const out = furnitureToPdfItems(asItems([img(3)]), [{ data: new Uint8Array(3), w: 1, h: 1 }], blobs)
    expect(out).toEqual([])
    expect(blobs).toHaveLength(0)
  })
  it('skips every image when no rgb list is given', () => {
    const blobs: Uint8Array[] = []
    expect(furnitureToPdfItems(asItems([img(0)]), undefined, blobs)).toEqual([])
    expect(blobs).toHaveLength(0)
  })
  it('keeps the other items around a skipped image', () => {
    const out = furnitureToPdfItems(asItems([SHAPE, img(9), SHAPE]), [], [])
    expect(out.map((i) => i.kind)).toEqual(['shape', 'shape'])
  })
})

describe('flattenAlpha (RGBA to RGB, onto white)', () => {
  it('alpha 0 is white whatever the color, alpha 255 is unchanged, 128 blends', () => {
    const rgba = Uint8Array.from([
      0, 0, 0, 0, //
      12, 34, 56, 255, //
      255, 0, 0, 128, //
    ])
    const rgb = flattenAlpha(rgba)
    expect(rgb).toHaveLength(9)
    expect(Array.from(rgb.subarray(0, 3))).toEqual([255, 255, 255])
    expect(Array.from(rgb.subarray(3, 6))).toEqual([12, 34, 56])
    const [r, g, b] = Array.from(rgb.subarray(6, 9))
    expect(r).toBe(255)
    expect(g).toBeGreaterThanOrEqual(126)
    expect(g).toBeLessThanOrEqual(128)
    expect(b).toBe(g)
  })
  it('returns nothing for nothing', () => {
    expect(flattenAlpha(new Uint8Array(0))).toHaveLength(0)
  })
})
