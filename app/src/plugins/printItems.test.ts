/* oxlint-disable lingui/no-unlocalized-strings -- test data */
/**
 * Executable spec for `checkPage` (docs/design/plugins/impl/M5-PLAN.md D19,
 * D20; work package W3a). One test per limit and per default.
 *
 * Decisions this spec pins where the design leaves a detail open:
 * - `checkPage` gets the `page` result `{ items: Item[] }` and does not know
 *   the page number; its `why` names the item as `item <0-based index>` and
 *   the limit by a word (matched below); the caller adds the page and the
 *   plugin. Path errors carry `position <0-based index of the first
 *   character that cannot continue valid path data>`; data that ends early
 *   reports the length of `d`.
 * - A text over 200 code points after `cleanText` is CUT to 200 with cleanText's
 *   ellipsis and reported in `cuts` (ruling Q6); other limits stay hard.
 * - The pixel check reads only the PNG signature and the IHDR chunk; this
 *   module does not decode.
 * - Clipping to the paper is a render concern (see the print tests).
 */
import { deflateSync } from 'node:zlib'
import { describe, expect, it } from 'vitest'
import { checkPage } from './printItems'

const PAPER = { w: 210, h: 297 }

// ---------------------------------------------------------------- PNG fixture

const CRC_TABLE = (() => {
  const t = new Uint32Array(256)
  for (let n = 0; n < 256; n++) {
    let c = n
    for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1
    t[n] = c >>> 0
  }
  return t
})()

function crc32(bytes: Uint8Array): number {
  let c = 0xffffffff
  for (const b of bytes) c = CRC_TABLE[(c ^ b) & 0xff] ^ (c >>> 8)
  return (c ^ 0xffffffff) >>> 0
}

function chunk(type: string, data: Uint8Array): Uint8Array {
  const out = new Uint8Array(12 + data.length)
  const dv = new DataView(out.buffer)
  dv.setUint32(0, data.length)
  for (let i = 0; i < 4; i++) out[4 + i] = type.charCodeAt(i)
  out.set(data, 8)
  dv.setUint32(8 + data.length, crc32(out.subarray(4, 8 + data.length)))
  return out
}

function concat(parts: Uint8Array[]): Uint8Array {
  const out = new Uint8Array(parts.reduce((n, p) => n + p.length, 0))
  let at = 0
  for (const p of parts) {
    out.set(p, at)
    at += p.length
  }
  return out
}

const SIGNATURE = Uint8Array.from([137, 80, 78, 71, 13, 10, 26, 10])

/** A PNG whose header says `w` x `h` (8-bit RGBA). With `pixels` the image
 *  data is real (2x2 and the like); without, there is no IDAT (header only). */
function png(w: number, h: number, opts: { pixels?: boolean; padTo?: number } = {}): Uint8Array {
  const ihdr = new Uint8Array(13)
  const dv = new DataView(ihdr.buffer)
  dv.setUint32(0, w)
  dv.setUint32(4, h)
  ihdr[8] = 8
  ihdr[9] = 6
  const parts = [SIGNATURE, chunk('IHDR', ihdr)]
  if (opts.pixels === true) {
    const raw = new Uint8Array(h * (1 + w * 4))
    for (let y = 0; y < h; y++) {
      for (let x = 0; x < w; x++) {
        const o = y * (1 + w * 4) + 1 + x * 4
        raw[o] = 200
        raw[o + 1] = 40 * x
        raw[o + 2] = 40 * y
        raw[o + 3] = 255
      }
    }
    parts.push(chunk('IDAT', new Uint8Array(deflateSync(raw))))
  }
  if (opts.padTo !== undefined) {
    const have = concat([...parts, chunk('IEND', new Uint8Array(0))]).length
    const padData = opts.padTo - have - 12
    if (padData < 0) throw new Error('fixture: padTo too small')
    parts.push(chunk('tEXt', new Uint8Array(padData)))
  }
  parts.push(chunk('IEND', new Uint8Array(0)))
  return concat(parts)
}

const b64 = (bytes: Uint8Array): string => Buffer.from(bytes).toString('base64')
const SMALL = png(2, 2, { pixels: true })

// ------------------------------------------------------------------- helpers

type Raw = Record<string, unknown>
const ok = (items: Raw[]) => checkPage({ items }, PAPER)
function one(item: Raw) {
  const r = ok([item])
  if (!r.ok) throw new Error(`expected ok, got: ${r.why}`)
  return r.items
}
function why(items: Raw[]): string {
  const r = ok(items)
  if (r.ok) throw new Error('expected a refusal')
  return r.why
}
const line = (over: Raw = {}): Raw => ({ kind: 'line', x1: 0, y1: 0, x2: 10, y2: 10, width: 0.2, ...over })
const text = (over: Raw = {}): Raw => ({ kind: 'text', x: 5, y: 5, size: 4, text: 'Hi', ...over })
const rect = (over: Raw = {}): Raw => ({ kind: 'rect', x: 1, y: 2, w: 30, h: 40, ...over })
const path = (d: string, over: Raw = {}): Raw => ({ kind: 'path', d, ...over })

// ------------------------------------------------------------------ the shape

describe('checkPage: the result', () => {
  it('accepts an empty page', () => {
    expect(checkPage({ items: [] }, PAPER)).toEqual({ ok: true, items: [], images: [], cuts: [] })
  })
  it('refuses a result that is not { items: [...] }', () => {
    for (const bad of [null, undefined, 3, 'x', [], {}, { items: 'no' }, { items: {} }]) {
      const r = checkPage(bad, PAPER)
      expect(r.ok, JSON.stringify(bad)).toBe(false)
    }
  })
  it('refuses an item that is not an object or has an unknown kind', () => {
    expect(why([null as unknown as Raw])).toMatch(/item 0\b/)
    expect(why([line(), { kind: 'circle', x: 1 }])).toMatch(/item 1\b/)
    expect(why([line(), { kind: 'circle', x: 1 }])).toMatch(/kind/i)
  })
})

describe('checkPage: limits', () => {
  it('requires finite numbers', () => {
    for (const bad of [NaN, Infinity, -Infinity, '5', null]) {
      expect(why([line(), line({ x2: bad })]), String(bad)).toMatch(/item 1\b.*\bx2\b|\bx2\b.*item 1\b/s)
    }
    expect(why([text({ y: Infinity })])).toMatch(/item 0\b/)
    expect(why([rect({ w: NaN })])).toMatch(/item 0\b/)
    expect(why([path('M 0 0 L 1 1', { width: NaN })])).toMatch(/item 0\b/)
  })

  it('accepts size 1 to 100 and refuses outside it', () => {
    expect(one(text({ size: 1 }))).toHaveLength(1)
    expect(one(text({ size: 100 }))).toHaveLength(1)
    expect(why([text({ size: 0.99 })])).toMatch(/item 0\b.*size|size.*item 0\b/is)
    expect(why([text({ size: 100.01 })])).toMatch(/item 0\b.*size|size.*item 0\b/is)
  })

  it('accepts width 0.05 to 20 on a line, rect and path and refuses outside it', () => {
    for (const make of [
      (width: number) => line({ width }),
      (width: number) => rect({ stroke: 0, width }),
      (width: number) => path('M 0 0 L 5 5', { stroke: 0, width }),
    ]) {
      expect(one(make(0.05))).toHaveLength(1)
      expect(one(make(20))).toHaveLength(1)
      expect(why([make(0.04)])).toMatch(/width/i)
      expect(why([make(20.01)])).toMatch(/width/i)
      expect(why([make(0.04)])).toMatch(/item 0\b/)
    }
  })

  it('accepts 2,000 items and refuses 2,001', () => {
    const many = (n: number) => Array.from({ length: n }, () => line())
    const good = ok(many(2000))
    expect(good.ok && good.items.length).toBe(2000)
    expect(why(many(2001))).toMatch(/items?\b.*2,?000|2,?000.*items?/is)
  })

  it('refuses a result over 900,000 characters of JSON', () => {
    const fat = () => path('M 0 0' + ' '.repeat(15000) + 'L 1 1')
    expect(ok(Array.from({ length: 55 }, fat)).ok).toBe(true) // ~825,000
    const r = ok(Array.from({ length: 62 }, fat)) // ~930,000
    expect(r.ok).toBe(false)
    if (!r.ok) expect(r.why).toMatch(/900,?000|json|too large|size of the result/i)
  })

  it('cleans text and cuts it over 200 characters after cleaning', () => {
    const [clean] = one(text({ text: '  a \n\t b  ' }))
    expect(clean).toMatchObject({ kind: 'text', text: 'a b' })
    // 300 characters before cleaning, 3 after.
    const [squeezed] = one(text({ text: 'a' + ' '.repeat(298) + 'b' }))
    expect(squeezed).toMatchObject({ text: 'a b' })
    const [hidden] = one(text({ text: '​'.repeat(300) + 'ok' }))
    expect(hidden).toMatchObject({ text: 'ok' })
    expect(one(text({ text: 'x'.repeat(200) }))).toHaveLength(1)
    expect(one(text({ text: 'x'.repeat(200) })).length).toBe(1)
    const r = ok([line(), text({ text: 'x'.repeat(201) })])
    expect(r.ok).toBe(true)
    if (!r.ok) return
    const t = r.items[1] as { text: string }
    expect([...t.text]).toHaveLength(200)
    expect(t.text.endsWith('\u2026')).toBe(true)
    expect(r.cuts).toHaveLength(1)
    expect(r.cuts[0]).toMatch(/item 1\b/)
    expect(r.cuts[0]).toMatch(/text/)
    expect(r.cuts[0]).toMatch(/200/)
    const none = ok([text({ text: 'x'.repeat(200) })])
    expect(none.ok && none.cuts).toEqual([])
    expect(why([text({ size: 500 })])).toMatch(/size/i)
  })

  it('accepts a dash of 8 numbers and refuses 9', () => {
    expect(one(line({ dash: [1, 2, 1, 2, 1, 2, 1, 2] }))).toHaveLength(1)
    expect(why([line({ dash: [1, 2, 1, 2, 1, 2, 1, 2, 1] })])).toMatch(/dash/i)
    expect(why([line({ dash: [1, NaN] })])).toMatch(/item 0\b/)
  })
})

// ---------------------------------------------------------------- path grammar

describe('checkPage: path data', () => {
  it('accepts M L H V C Q Z in both cases', () => {
    for (const d of [
      'M 0 0 L 10 0 H 20 V 10 C 20 20 10 20 0 10 Q 5 5 0 0 Z',
      'm 0 0 l 10 0 h 10 v 10 c 0 10 -10 10 -20 0 q -5 -5 -10 0 z',
      'M0,0L10,10',
      'M 0 0 10 10 20 0',
      'M 1e1 -2.5 L .5 5',
    ]) {
      expect(ok([path(d)]).ok, d).toBe(true)
    }
  })

  it('refuses arcs and the smooth forms and says where', () => {
    expect(why([path('M 0 0 A 5 5 0 0 1 10 10')])).toMatch(/position 6\b/)
    expect(why([path('M 0 0 a 5 5 0 0 1 10 10')])).toMatch(/position 6\b/)
    expect(why([path('M 0 0 C 1 1 2 2 3 3 S 4 4 5 5')])).toMatch(/position 20\b/)
    expect(why([path('M 0 0 Q 1 1 2 2 T 4 4')])).toMatch(/position 16\b/)
    expect(why([path('M 0 0 s 1 1 2 2')])).toMatch(/position 6\b/)
  })

  it('refuses malformed data and says where', () => {
    expect(why([path('L 1 1')])).toMatch(/position 0\b/) // must start with M
    expect(why([path('M 0 0 L 10')])).toMatch(/position 10\b/) // ends early
    expect(why([path('M 0 0 X')])).toMatch(/position 6\b/)
    expect(why([path('M 0 0 L 1 x')])).toMatch(/position 10\b/)
    expect(why([path('M 0 0 L 1 1', { d: 5 })])).toMatch(/item 0\b/)
    expect(why([path('M 0 0 H')])).toMatch(/position 7\b/)
  })

  it('accepts 16,384 characters and refuses one more', () => {
    const pad = (n: number) => 'M 0 0' + ' '.repeat(n - 5 - 5) + 'L 1 1'
    expect(pad(16384)).toHaveLength(16384)
    expect(ok([path(pad(16384))]).ok).toBe(true)
    const r = ok([path(pad(16385))])
    expect(r.ok).toBe(false)
    if (!r.ok) expect(r.why).toMatch(/item 0\b[\s\S]*16,?384|16,?384[\s\S]*item 0\b/)
  })

  it('accepts 2,000 segments and refuses 2,001', () => {
    const segs = (n: number) => 'M 0 0' + ' L 1 1'.repeat(n - 1) // M counts as a segment
    expect(ok([path(segs(2000))]).ok).toBe(true)
    const r = ok([path(segs(2001))])
    expect(r.ok).toBe(false)
    if (!r.ok) expect(r.why).toMatch(/segment/i)
  })
})

// ------------------------------------------------------------- D20 conversions

describe('checkPage: conversion to furniture items', () => {
  it('converts a path to a shape with absolute coordinates', () => {
    const [s] = one(path('M 10 10 L 20 10 20 20 Z', { fill: 0.5 }))
    expect(s).toEqual({
      kind: 'shape',
      ops: [['M', 10, 10], ['L', 20, 10], ['L', 20, 20], ['Z']],
      fillGray: 0.5,
      widthMm: 0.2,
      role: 'plugin',
    })
  })

  it('makes relative commands absolute and rewrites H and V', () => {
    const [s] = one(path('m 10 10 l 5 5 h 10 v -5 H 0 V 0 h 1 v 1', { stroke: 0.2, width: 0.5 }))
    expect(s).toMatchObject({
      kind: 'shape',
      strokeGray: 0.2,
      widthMm: 0.5,
      ops: [['M', 10, 10], ['L', 15, 15], ['L', 25, 15], ['L', 25, 10], ['L', 0, 10], ['L', 0, 0], ['L', 1, 0], ['L', 1, 1]],
    })
  })

  it('rewrites a quadratic as the exact cubic', () => {
    const [s] = one(path('M 0 0 Q 9 9 18 0', { stroke: 0 }))
    if (s.kind !== 'shape') throw new Error('shape expected')
    const [m, c] = s.ops
    expect(m).toEqual(['M', 0, 0])
    expect(c[0]).toBe('C')
    const want = [6, 6, 12, 6, 18, 0]
    want.forEach((v, i) => expect((c as number[] & string[])[i + 1]).toBeCloseTo(v, 9))
    expect(s.ops).toHaveLength(2)
  })

  it('rewrites a relative quadratic from the current point', () => {
    const [s] = one(path('M 10 10 q 3 6 6 0', { stroke: 0 }))
    if (s.kind !== 'shape') throw new Error('shape expected')
    const c = s.ops[1] as unknown as number[]
    ;[12, 14, 14, 14, 16, 10].forEach((v, i) => expect(c[i + 1]).toBeCloseTo(v, 9))
  })

  it('keeps cubics and returns to the subpath start after Z', () => {
    const [s] = one(path('M 5 5 C 6 6 7 7 8 8 Z l 1 1', { stroke: 0 }))
    if (s.kind !== 'shape') throw new Error('shape expected')
    expect(s.ops).toEqual([['M', 5, 5], ['C', 6, 6, 7, 7, 8, 8], ['Z'], ['L', 6, 6]])
  })

  it('converts a filled rect to a shape', () => {
    const [s] = one(rect({ fill: 0.8, stroke: 0.1, width: 0.4 }))
    expect(s).toEqual({
      kind: 'shape',
      ops: [['M', 1, 2], ['L', 31, 2], ['L', 31, 42], ['L', 1, 42], ['Z']],
      fillGray: 0.8,
      strokeGray: 0.1,
      widthMm: 0.4,
      role: 'plugin',
    })
  })

  it('converts a plain rect to the rect kind, line and text to theirs, all with role plugin', () => {
    expect(one(rect({ stroke: 0.3, width: 0.6 }))).toEqual([
      { kind: 'rect', x: 1, y: 2, w: 30, h: 40, strokeMm: 0.6, gray: 0.3, role: 'plugin' },
    ])
    expect(one(line({ x1: 1, y1: 2, x2: 3, y2: 4, width: 0.5, gray: 0.25, dash: [2, 1] }))).toEqual([
      { kind: 'line', x1: 1, y1: 2, x2: 3, y2: 4, widthMm: 0.5, gray: 0.25, dash: [2, 1], role: 'plugin' },
    ])
    expect(one(text({ x: 7, y: 8, size: 3.5, text: 'Label', gray: 0.2, bold: true, align: 'right', rotate: 90 }))).toEqual([
      { kind: 'text', x: 7, y: 8, sizeMm: 3.5, text: 'Label', gray: 0.2, bold: true, align: 'right', rotate: 90, role: 'plugin' },
    ])
  })

  it('keeps item order across kinds', () => {
    const items = one(line()).concat(one(text()))
    const r = ok([line(), path('M 0 0 L 1 1', { fill: 0 }), text(), rect({ fill: 1 })])
    expect(items).toHaveLength(2)
    expect(r.ok && r.items.map((i) => i.kind)).toEqual(['line', 'shape', 'text', 'shape'])
  })
})

describe('checkPage: defaults', () => {
  it('gray defaults to 0 for line and text', () => {
    expect(one(line())[0]).toMatchObject({ gray: 0 })
    expect(one(text())[0]).toMatchObject({ gray: 0 })
  })
  it('a text with no align is left and a line with no dash has none', () => {
    expect(one(text())[0]).toMatchObject({ align: 'left' })
    expect((one(line())[0] as { dash?: number[] }).dash).toBeUndefined()
  })
  it('width defaults to 0.2', () => {
    expect(one(rect({ stroke: 0 }))[0]).toMatchObject({ kind: 'rect', strokeMm: 0.2 })
    expect(one(rect({ fill: 0.5 }))[0]).toMatchObject({ kind: 'shape', widthMm: 0.2 })
    expect(one(path('M 0 0 L 1 1', { stroke: 0 }))[0]).toMatchObject({ widthMm: 0.2 })
  })
  it('a rect or path with neither fill nor stroke is stroked black at 0.2', () => {
    expect(one(rect())[0]).toEqual({ kind: 'rect', x: 1, y: 2, w: 30, h: 40, strokeMm: 0.2, gray: 0, role: 'plugin' })
    const [p] = one(path('M 0 0 L 1 1'))
    expect(p).toMatchObject({ kind: 'shape', strokeGray: 0, widthMm: 0.2 })
    expect((p as { fillGray?: number }).fillGray).toBeUndefined()
  })
  it('a path with only fill is not stroked', () => {
    const [p] = one(path('M 0 0 L 1 1 L 0 1 Z', { fill: 0.4 }))
    expect((p as { strokeGray?: number }).strokeGray).toBeUndefined()
  })
  it('a path with both fill and stroke keeps both, including gray 0', () => {
    expect(one(path('M 0 0 L 1 1', { fill: 0, stroke: 0 }))[0]).toMatchObject({ fillGray: 0, strokeGray: 0 })
  })
})

// --------------------------------------------------------------------- images

describe('checkPage: images', () => {
  const image = (png64: string, over: Raw = {}): Raw => ({ kind: 'image', x: 10, y: 20, w: 30, h: 40, png: png64, ...over })

  it('base64-decodes the PNG bytes and points the item at them', () => {
    const r = ok([line(), image(b64(SMALL))])
    expect(r.ok).toBe(true)
    if (!r.ok) return
    expect(r.items[1]).toEqual({ kind: 'image', x: 10, y: 20, w: 30, h: 40, image: 0, role: 'plugin' })
    expect(r.images).toHaveLength(1)
    expect(Array.from(r.images[0])).toEqual(Array.from(SMALL))
  })

  it('numbers images in the order they come', () => {
    const other = png(3, 1, { pixels: true })
    const r = ok([image(b64(SMALL)), text(), image(b64(other))])
    expect(r.ok && r.items.map((i) => (i.kind === 'image' ? i.image : -1))).toEqual([0, -1, 1])
    expect(r.ok && r.images.map((i) => i.length)).toEqual([SMALL.length, other.length])
  })

  it('refuses a data: prefix, bad base64 and non-PNG bytes', () => {
    expect(why([image('data:image/png;base64,' + b64(SMALL))])).toMatch(/item 0\b.*png|png.*item 0\b/is)
    expect(why([image('@@@not base64@@@')])).toMatch(/png/i)
    expect(why([image(b64(Uint8Array.from([1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33])))])).toMatch(/png/i)
    expect(why([image('')])).toMatch(/png/i)
    expect(why([image(b64(SMALL.subarray(0, 20)))])).toMatch(/png/i) // header cut short
  })

  it('refuses a wrong signature even with a good header', () => {
    const bad = SMALL.slice()
    bad[1] = 0x51
    expect(why([image(b64(bad))])).toMatch(/png/i)
  })

  it('refuses a zero-size header', () => {
    expect(why([image(b64(png(0, 5)))])).toMatch(/png|pixel/i)
  })

  it('accepts 1,000,000 pixels and refuses more, from the header alone', () => {
    expect(ok([image(b64(png(1000, 1000)))]).ok).toBe(true)
    const r = ok([image(b64(png(1001, 1000)))])
    expect(r.ok).toBe(false)
    if (!r.ok) expect(r.why).toMatch(/pixel/i)
    expect(ok([image(b64(png(100000, 100000)))]).ok).toBe(false) // no overflow into acceptance
    expect(ok([image(b64(png(4294967295, 1)))]).ok).toBe(false)
  })

  it('accepts 262,144 characters of base64 and refuses more', () => {
    const atLimit = png(2, 2, { pixels: true, padTo: 196608 })
    expect(b64(atLimit)).toHaveLength(262144)
    expect(ok([image(b64(atLimit))]).ok).toBe(true)
    const over = png(2, 2, { pixels: true, padTo: 196611 })
    expect(b64(over).length).toBeGreaterThan(262144)
    const r = ok([image(b64(over))])
    expect(r.ok).toBe(false)
    if (!r.ok) expect(r.why).toMatch(/item 0\b[\s\S]*262,?144|262,?144[\s\S]*item 0\b/)
  })

  it('accepts 8 images and refuses 9', () => {
    const imgs = (n: number) => Array.from({ length: n }, () => image(b64(SMALL)))
    const eight = ok(imgs(8))
    expect(eight.ok && eight.images.length).toBe(8)
    const r = ok(imgs(9))
    expect(r.ok).toBe(false)
    if (!r.ok) expect(r.why).toMatch(/image/i)
  })

  it('needs finite coordinates', () => {
    expect(why([image(b64(SMALL), { w: Infinity })])).toMatch(/item 0\b/)
    expect(why([image(b64(SMALL), { x: 'a' })])).toMatch(/item 0\b/)
  })
})

// ------------------------------------------------- round 2 (lead rulings, audit)

describe('checkPage: required fields', () => {
  const refused = (item: Raw, field?: RegExp) => {
    const w = why([line(), item])
    expect(w).toMatch(/item 1\b/)
    if (field !== undefined) expect(w).toMatch(field)
  }
  it('a line needs its width and its coordinates', () => {
    const { width: _w, ...noWidth } = line()
    refused(noWidth, /width/i)
    const { x1: _x, ...noX } = line()
    refused(noX, /x1/)
  })
  it('a text needs size and a string text', () => {
    const { size: _s, ...noSize } = text()
    refused(noSize, /size/i)
    const { text: _t, ...noText } = text()
    refused(noText, /text/i)
    refused(text({ text: 5 }), /text/i)
    refused(text({ text: null }), /text/i)
  })
  it('a text refuses an unknown align and a non-boolean bold', () => {
    refused(text({ align: 'middle' }), /align/i)
    refused(text({ bold: 'yes' }), /bold/i)
    expect(one(text({ align: 'center', bold: false }))).toHaveLength(1)
  })
  it('a rect needs x, y, w and h', () => {
    for (const k of ['x', 'y', 'w', 'h']) {
      const r = rect()
      delete r[k]
      refused(r, new RegExp(`\\b${k}\\b`))
    }
  })
  it('an image needs a png string and a box', () => {
    const img: Raw = { kind: 'image', x: 1, y: 1, w: 5, h: 5 }
    refused(img, /png/i)
    refused({ ...img, png: 7 }, /png/i)
    refused({ ...img, png: b64(SMALL), w: undefined }, /\bw\b/)
  })
  it('a path needs a string d', () => {
    refused({ kind: 'path' }, /\bd\b|path/i)
    refused({ kind: 'path', d: null }, /\bd\b|path/i)
  })
})

describe('checkPage: rulings on edge values', () => {
  it('accepts an empty d and M 0 0, which draw nothing', () => {
    for (const d of ['', '   ', 'M 0 0']) {
      const [s] = one(path(d))
      expect(s.kind).toBe('shape')
    }
  })

  it('clamps gray, fill and stroke to 0..1', () => {
    expect(one(line({ gray: -1 }))[0]).toMatchObject({ gray: 0 })
    expect(one(line({ gray: 7 }))[0]).toMatchObject({ gray: 1 })
    expect(one(text({ gray: 2 }))[0]).toMatchObject({ gray: 1 })
    expect(one(path('M 0 0 L 1 1', { fill: -0.5, stroke: 1.5 }))[0]).toMatchObject({ fillGray: 0, strokeGray: 1 })
    expect(one(rect({ fill: 9 }))[0]).toMatchObject({ kind: 'shape', fillGray: 1 })
    expect(one(rect({ stroke: -3 }))[0]).toMatchObject({ kind: 'rect', gray: 0 })
  })

  it('refuses a negative dash entry; an all-zero dash means solid', () => {
    expect(why([line({ dash: [1, -1] })])).toMatch(/dash/i)
    expect(why([line({ dash: [1, -1] })])).toMatch(/item 0\b/)
    const [l] = one(line({ dash: [0, 0] }))
    const dash = (l as { dash?: number[] }).dash
    expect(dash === undefined || dash.length === 0).toBe(true)
    expect(one(line({ dash: [0, 2] }))).toHaveLength(1)
  })

  it('width with neither fill nor stroke is the default black stroke at that width', () => {
    expect(one(rect({ width: 0.7 }))[0]).toEqual({ kind: 'rect', x: 1, y: 2, w: 30, h: 40, strokeMm: 0.7, gray: 0, role: 'plugin' })
    expect(one(path('M 0 0 L 1 1', { width: 0.7 }))[0]).toMatchObject({ kind: 'shape', strokeGray: 0, widthMm: 0.7 })
  })

  it('drops a text that is empty after cleaning, without refusing the page', () => {
    for (const t of ['', '   ', '\u200b\u200b', '\n\t']) {
      const r = ok([line(), text({ text: t }), line()])
      expect(r.ok, JSON.stringify(t)).toBe(true)
      expect(r.ok && r.items.map((i) => i.kind)).toEqual(['line', 'line'])
    }
  })

  it('counts 200 characters as code points', () => {
    expect(one(text({ text: '\u{1F600}'.repeat(200) }))).toHaveLength(1)
    const r = ok([text({ text: '\u{1F600}'.repeat(201) })])
    expect(r.ok && [...(r.items[0] as { text: string }).text].length).toBe(200)
    expect(r.ok && r.cuts).toHaveLength(1)
  })

  it('refuses an image with w or h of zero or less', () => {
    const img = (over: Raw) => ({ kind: 'image', x: 0, y: 0, w: 5, h: 5, png: b64(SMALL), ...over })
    expect(why([img({ w: 0 })])).toMatch(/item 0\b/)
    expect(why([img({ h: -2 })])).toMatch(/item 0\b/)
    expect(why([img({ w: -1 })])).toMatch(/\bw\b/)
  })

  it('normalizes a rect with a negative w or h to a positive extent; zero draws nothing', () => {
    expect(one(rect({ x: 10, y: 20, w: -4, h: -6, stroke: 0 }))[0]).toMatchObject({ kind: 'rect', x: 6, y: 14, w: 4, h: 6 })
    expect(one(rect({ x: 10, y: 20, w: -4, h: 6, fill: 0.5 }))[0]).toMatchObject({
      kind: 'shape',
      ops: [['M', 6, 20], ['L', 10, 20], ['L', 10, 26], ['L', 6, 26], ['Z']],
    })
    const r = ok([rect({ w: 0 }), rect({ h: 0, fill: 0 }), line()])
    expect(r.ok).toBe(true)
    expect(r.ok && r.items.map((i) => i.kind)).toEqual(['line'])
  })
})

describe('checkPage: compact path number grammar', () => {
  it('accepts numbers that run together', () => {
    expect(one(path('M0-1L.5.5', { stroke: 0 }))[0]).toMatchObject({ ops: [['M', 0, -1], ['L', 0.5, 0.5]] })
    expect(one(path('M1e-1,2', { stroke: 0 }))[0]).toMatchObject({ ops: [['M', 0.1, 2]] })
    expect(one(path('M5 5l-1-1', { stroke: 0 }))[0]).toMatchObject({ ops: [['M', 5, 5], ['L', 4, 4]] })
  })
  it('reports where a malformed number is', () => {
    expect(why([path('M 0 0 L 1e 2')])).toMatch(/position (9|10)\b/)
    expect(why([path('M 0 0 L --1 2')])).toMatch(/position (8|9)\b/)
    expect(why([path('M 0 0 L . 2')])).toMatch(/position (8|9)\b/)
  })
})

// ------------------------------------------------- review fixes (M01, M02, M03, M10, M21, M05)

describe('checkPage: numbers past what a page can hold', () => {
  const ops = (item: Raw) => (one(item)[0] as { ops: unknown[][] }).ops
  it('refuses a path number that overflows to infinity, and says why', () => {
    for (const d of ['M 0 0 L 1e999 0', 'M 0 0 L -1e400 5', 'M 1e308 0 l 1e308 0', 'M 1e308 0 q 1e308 0 0 0']) {
      const r = ok([path(d)])
      expect(r.ok, d).toBe(false)
      if (!r.ok) {
        expect(r.why, d).toMatch(/item 0\b.*finite/)
        expect(r.code, d).toBe('path')
      }
    }
  })
  it('never hands the PDF writer a number JSON turns into null', () => {
    const r = ok([path('M 0 0 L 9e307 1 l 9e307 1'), line({ x2: 1e308 }), text({ x: -1e308 }), rect({ x: 1e308, w: -1e308, fill: 0.5 })])
    if (r.ok) expect(JSON.stringify(r.items)).not.toMatch(/null/)
    else expect(r.why).toMatch(/finite/)
  })
  it('clamps far but finite coordinates to 1e6 mm instead of zeroing them', () => {
    expect(ops(path('M 0 0 L 1e13 5'))).toEqual([['M', 0, 0], ['L', 1e6, 5]])
    expect(ops(path('M 0 0 h -1e300'))).toEqual([['M', 0, 0], ['L', -1e6, 0]])
    expect(one(line({ x2: 1e308, y1: -1e300 }))[0]).toMatchObject({ x2: 1e6, y1: -1e6 })
    expect(one(text({ x: 1e20 }))[0]).toMatchObject({ x: 1e6 })
    expect(one(rect({ x: 1e30, w: 1e30 }))).toEqual([])
    for (const o of ops(rect({ x: -1e300, w: 1e300, fill: 0 })).flat()) {
      if (typeof o === 'number') expect(Math.abs(o)).toBeLessThanOrEqual(1e6)
    }
    expect(one(line({ dash: [1e300, 2] }))[0]).toMatchObject({ dash: [1e6, 2] })
  })
  it('clamps the ends of a box, not its origin and length, so a box that straddles the limit still covers the page', () => {
    expect(one(rect({ x: -2e6, y: -2e6, w: 3e6, h: 3e6 }))[0]).toMatchObject({ kind: 'rect', x: -1e6, y: -1e6, w: 2e6, h: 2e6 })
    expect(one(rect({ x: 5, y: 5, w: -3e6, h: 10 }))[0]).toMatchObject({ x: -1e6, w: 1e6 + 5 })
    const o = ops(rect({ x: -2e6, y: -2e6, w: 3e6, h: 3e6, fill: 0.9 }))
    expect(o[1]).toEqual(['L', 1e6, -1e6])
    const img = one({ kind: 'image', x: -2e6, y: -2e6, w: 3e6, h: 3e6, png: b64(SMALL) })[0]
    expect(img).toMatchObject({ kind: 'image', x: -1e6, y: -1e6, w: 2e6, h: 2e6 })
  })
  it('treats a dash whose entries are all under 0.01 mm as solid', () => {
    const [l] = one(line({ dash: [1e-9, 0.005] }))
    expect((l as { dash?: number[] }).dash).toBeUndefined()
    expect(one(line({ dash: [0.01, 0.005] }))[0]).toMatchObject({ dash: [0.01, 0.005] })
  })
})

describe('checkPage: unknown keys', () => {
  it('refuses an unknown key on any kind of item, naming the item', () => {
    const items: Raw[] = [line({ colour: 0.5 }), text({ siez: 5 }), rect({ fil: 0 }), path('M 0 0', { strok: 0 })]
    for (const item of items) {
      const r = ok([item])
      expect(r.ok, JSON.stringify(item)).toBe(false)
      if (!r.ok) {
        expect(r.why).toMatch(/item 0\b.*unknown key/)
        expect(r.code).toBe('key')
      }
    }
    const img = { kind: 'image', x: 0, y: 0, w: 5, h: 5, png: b64(SMALL), alt: 'x' }
    expect(why([img])).toMatch(/unknown key/)
  })
  it('refuses an unknown key on the page result', () => {
    const r = checkPage({ items: [], title: 'x' }, PAPER)
    expect(r.ok).toBe(false)
    if (!r.ok) expect(r.why).toMatch(/unknown key/)
  })
  it('accepts every key the design lists', () => {
    expect(one(line({ gray: 0.5, dash: [1, 1] }))).toHaveLength(1)
    expect(one(text({ gray: 0, bold: true, align: 'center', rotate: 90 }))).toHaveLength(1)
    expect(one(rect({ fill: 0.5, stroke: 0, width: 0.3 }))).toHaveLength(1)
    expect(one(path('M 0 0 L 1 1', { fill: 0.5, stroke: 0, width: 0.3 }))).toHaveLength(1)
    expect(one({ kind: 'image', x: 0, y: 0, w: 5, h: 5, png: b64(SMALL) })).toHaveLength(1)
  })
})

describe('checkPage: reason codes carry no plugin text', () => {
  it('codes a refusal by its reason, not by what the plugin wrote', () => {
    const a = ok([{ kind: 'circle-aaaaaaaa' }])
    const b = ok([line(), { kind: 'zzz' }])
    expect(a.ok || b.ok).toBe(false)
    if (!a.ok && !b.ok) {
      expect(a.code).toBe('kind')
      expect(b.code).toBe(a.code)
    }
  })
})
