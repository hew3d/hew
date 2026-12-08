// @vitest-environment jsdom
/* oxlint-disable lingui/no-unlocalized-strings -- test data */
/**
 * Executable spec (work package W3a, docs/design/plugins/impl/M5-PLAN.md
 * D20-D22, section 4 A1/A5): the `shape` and `image` furniture kinds and the
 * `plugin` role in both renderers.
 *
 * Contracts pinned here where the design leaves the exact shape open:
 * - `FurnitureSvg` and `PrintPageModel` take `images?: string[]`, the blob
 *   URLs of the page's decoded images; an `image` item's `image` indexes it.
 * - (PDF side: pluginPdfItems.test.ts, a node-environment file.)
 * - `furnitureToPdfItems(items, rgb?, blobs?)`: `rgb` is the page's decoded
 *   images (`{ data, w, h }`, raw RGB, alpha already flattened onto white);
 *   an `image` item appends `data` to `blobs` and emits an `rgb` item whose
 *   `data` is that blob index.
 * - PDF `shape` item: `{ kind: 'shape', ops, fill?, stroke?, width_mm }`
 *   (gray values); ops are the furniture `ShapeOp`s unchanged.
 * - An unknown `kind` throws in both renderers (the exhaustive `never`
 *   check, A5), so a new kind can never fall through silently.
 * - Clipping at the paper edge is the page box: the page `<section>` clips
 *   (`overflow: hidden`), the SVG does not clip on its own, and the PDF page
 *   box clips, so no item is dropped or rewritten for reaching past it.
 * - `waitForPrintImages` waits on SVG `<image>` elements through an
 *   `Image` it makes for each `href`, and `decode()`s it.
 */
import { afterEach, describe, expect, it, vi } from 'vitest'

import React from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import type { FurnitureItem } from './furniture'
import type { PrintLayout, TileSpec } from './layout'
import { FurnitureSvg, PrintPage, PRINT_ROOT_ID, waitForPrintImages, type PrintPageModel } from './PrintDocument'

const LAYOUT = { page: { paper: { w: 210, h: 297 } } } as unknown as PrintLayout
const TILE = { id: 't0', page: 0, imageRectMm: { x: 10, y: 10, w: 190, h: 277 } } as unknown as TileSpec

const asItems = (items: unknown[]): FurnitureItem[] => items as FurnitureItem[]

const SHAPE = {
  kind: 'shape',
  ops: [['M', 10, 10], ['L', 20, 10], ['C', 25, 10, 30, 15, 30, 20], ['L', 10, 20], ['Z']],
  fillGray: 0.5,
  strokeGray: 0.1,
  widthMm: 0.4,
  role: 'plugin',
}

function dom(items: unknown[], images?: string[]): Document {
  const html = renderToStaticMarkup(<FurnitureSvg layout={LAYOUT} items={asItems(items)} {...(images !== undefined ? { images } : {})} />)
  return new DOMParser().parseFromString(`<body>${html}</body>`, 'text/html')
}

/** `M 1 2 L 3 4 Z` or `M1,2L3,4Z` alike: command letters and numbers in order. */
const tokens = (d: string): (string | number)[] =>
  d
    .replace(/([MLCZ])/g, ' $1 ')
    .trim()
    .split(/[\s,]+/)
    .map((t) => (/^[MLCZ]$/.test(t) ? t : Number(t)))

describe('FurnitureSvg: shape', () => {
  it('draws a path whose d is rebuilt from the ops, with fill, stroke and width', () => {
    const p = dom([SHAPE]).querySelector('path')!
    expect(tokens(p.getAttribute('d')!)).toEqual(['M', 10, 10, 'L', 20, 10, 'C', 25, 10, 30, 15, 30, 20, 'L', 10, 20, 'Z'])
    expect(p.getAttribute('fill')).toBe('rgb(128,128,128)')
    expect(p.getAttribute('stroke')).toBe('rgb(26,26,26)')
    expect(p.getAttribute('stroke-width')).toBe('0.4')
    expect(p.getAttribute('data-role')).toBe('plugin')
  })

  it('a missing fill is none and a missing stroke is none', () => {
    const fillOnly = dom([{ ...SHAPE, strokeGray: undefined }]).querySelector('path')!
    expect(fillOnly.getAttribute('stroke')).toBe('none')
    const strokeOnly = dom([{ ...SHAPE, fillGray: undefined }]).querySelector('path')!
    expect(strokeOnly.getAttribute('fill')).toBe('none')
    expect(strokeOnly.getAttribute('stroke')).not.toBe('none')
  })

  it('gray 0 is black, not absent', () => {
    const p = dom([{ ...SHAPE, fillGray: 0, strokeGray: 0 }]).querySelector('path')!
    expect(p.getAttribute('fill')).toBe('rgb(0,0,0)')
    expect(p.getAttribute('stroke')).toBe('rgb(0,0,0)')
  })

  it('uses the default fill rule and no evenodd', () => {
    expect(dom([SHAPE]).querySelector('path')!.getAttribute('fill-rule')).not.toBe('evenodd')
  })

  it('keeps coordinates that reach past the paper', () => {
    const wide = { ...SHAPE, ops: [['M', -50, -50], ['L', 500, 500], ['Z']] }
    expect(tokens(dom([wide]).querySelector('path')!.getAttribute('d')!)).toEqual(['M', -50, -50, 'L', 500, 500, 'Z'])
  })
})

describe('FurnitureSvg: image', () => {
  const IMG = { kind: 'image', x: 10, y: 20, w: 30, h: 40, image: 1, role: 'plugin' }

  it('draws an SVG image from the page image list, stretched to its box', () => {
    const el = dom([IMG], ['blob:a', 'blob:b']).querySelector('image')!
    expect(el.getAttribute('href') ?? el.getAttribute('xlink:href')).toBe('blob:b')
    expect(el.getAttribute('x')).toBe('10')
    expect(el.getAttribute('y')).toBe('20')
    expect(el.getAttribute('width')).toBe('30')
    expect(el.getAttribute('height')).toBe('40')
    expect(el.getAttribute('preserveAspectRatio')).toBe('none')
    expect(el.getAttribute('data-role')).toBe('plugin')
  })

  it('draws nothing, and does not throw, for an index the list does not have', () => {
    expect(dom([IMG], ['blob:a']).querySelector('image')).toBeNull()
    expect(dom([IMG]).querySelector('image')).toBeNull()
  })
})

describe('FurnitureSvg: the plugin role and the existing kinds', () => {
  it('carries role plugin on line, rect and text', () => {
    const d = dom([
      { kind: 'line', x1: 0, y1: 0, x2: 5, y2: 5, widthMm: 0.2, gray: 0, role: 'plugin' },
      { kind: 'rect', x: 1, y: 1, w: 5, h: 5, strokeMm: 0.2, gray: 0, role: 'plugin' },
      { kind: 'text', x: 2, y: 2, sizeMm: 3, text: 'Hi', gray: 0, align: 'left', role: 'plugin' },
    ])
    for (const tag of ['line', 'rect', 'text']) expect(d.querySelector(tag)!.getAttribute('data-role')).toBe('plugin')
  })

  it('throws on a kind it does not know (exhaustive never check)', () => {
    const quiet = vi.spyOn(console, 'error').mockImplementation(() => undefined)
    expect(() => dom([{ kind: 'bogus', role: 'plugin' }])).toThrow()
    quiet.mockRestore()
  })
})

describe('clipping at the paper edge', () => {
  const model = (furniture: unknown[], images?: string[]): PrintPageModel =>
    ({ tile: TILE, furniture: asItems(furniture), imageUrl: null, blank: true, ...(images !== undefined ? { images } : {}) }) as PrintPageModel

  it('the page section clips and the SVG does not clip itself', () => {
    const html = renderToStaticMarkup(<PrintPage layout={LAYOUT} page={model([SHAPE])} />)
    const d = new DOMParser().parseFromString(`<body>${html}</body>`, 'text/html')
    const section = d.querySelector('section.hew-print-page') as HTMLElement
    expect(section.style.overflow).toBe('hidden')
    const svg = section.querySelector('svg.hew-print-furniture') as SVGElement
    expect(svg.getAttribute('style')).toMatch(/overflow:\s*visible/)
    expect(d.querySelector('clipPath')).toBeNull()
  })

  it('PrintPage passes the page images to the SVG', () => {
    const html = renderToStaticMarkup(<PrintPage layout={LAYOUT} page={model([{ kind: 'image', x: 0, y: 0, w: 5, h: 5, image: 0, role: 'plugin' }], ['blob:z'])} />)
    const d = new DOMParser().parseFromString(`<body>${html}</body>`, 'text/html')
    expect(d.querySelector('image')!.getAttribute('href')).toBe('blob:z')
  })

})

describe('waitForPrintImages: SVG image elements', () => {
  afterEach(() => {
    vi.unstubAllGlobals()
    document.body.innerHTML = ''
  })

  function mount(hrefs: string[]): HTMLElement {
    const root = document.createElement('div')
    root.id = PRINT_ROOT_ID
    root.innerHTML = `<section><svg xmlns="http://www.w3.org/2000/svg">${hrefs.map((h) => `<image href="${h}" x="0" y="0" width="5" height="5"></image>`).join('')}</svg></section>`
    document.body.appendChild(root)
    return root
  }

  /** An `Image` whose `decode()` the test settles by hand. */
  function stubImage() {
    const made: { src: string; settle: (ok: boolean) => void }[] = []
    class FakeImage {
      src = ''
      complete = false
      decode(): Promise<void> {
        return new Promise<void>((resolve, reject) => {
          made.push({ src: this.src, settle: (good) => (good ? resolve() : reject(new Error('decode failed'))) })
        })
      }
    }
    vi.stubGlobal('Image', FakeImage)
    return made
  }

  it('waits until every SVG image has decoded', async () => {
    const made = stubImage()
    const root = mount(['blob:one', 'blob:two'])
    let done = false
    const p = waitForPrintImages(root).then(() => {
      done = true
    })
    await vi.waitFor(() => expect(made).toHaveLength(2))
    expect(made.map((m) => m.src).sort()).toEqual(['blob:one', 'blob:two'])
    made[0].settle(true)
    await new Promise((r) => setTimeout(r, 0))
    expect(done).toBe(false)
    made[1].settle(true)
    await p
    expect(done).toBe(true)
  })

  it('a decode failure does not hang or reject', async () => {
    const made = stubImage()
    const root = mount(['blob:bad'])
    const p = waitForPrintImages(root)
    await vi.waitFor(() => expect(made).toHaveLength(1))
    made[0].settle(false)
    await expect(p).resolves.toBeUndefined()
  })

  it('still resolves at once for a root with no images', async () => {
    stubImage()
    await expect(waitForPrintImages(mount([]))).resolves.toBeUndefined()
    await expect(waitForPrintImages(null)).resolves.toBeUndefined()
  })
})

describe('CSP allows blob: images in every policy (D22)', () => {
  it('every img-src in shells/csp/policies.json lists blob:', async () => {
    const { readFileSync } = await import('node:fs')
    const { resolve } = await import('node:path')
    const file = resolve(process.cwd(), '../shells/csp/policies.json') // vitest runs from app/
    const found: string[] = []
    const walk = (v: unknown): void => {
      if (typeof v === 'string') {
        if (/(^|;)\s*default-src\b/.test(v)) found.push(v)
      } else if (v !== null && typeof v === 'object') {
        for (const x of Object.values(v)) walk(x)
      }
    }
    walk(JSON.parse(readFileSync(file, 'utf8')))
    expect(found.length).toBeGreaterThan(0)
    for (const policy of found) {
      const img = policy.split(';').map((d) => d.trim()).find((d) => d.startsWith('img-src'))
      expect(img, policy).toBeDefined()
      expect(img!.split(/\s+/)).toContain('blob:')
    }
  })
})
