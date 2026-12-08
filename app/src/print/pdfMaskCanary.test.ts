// @vitest-environment jsdom
/**
 * A browser that returns made-up pixels from getImageData (fingerprint
 * resistance) must not get masks: the alpha plane would be noise. Once per
 * build a cleared canvas is read back; any nonzero alpha makes every mask
 * fail, so the text items stay (docs/design/pdf-fonts.md decision 20).
 */
import { afterEach, describe, expect, it, vi } from 'vitest'
import { assemblePdf, type AssembleDeps, type AssembleSpec } from './assemblePdf'
import { createMaskMaker } from './pdfMask'

afterEach(() => {
  vi.restoreAllMocks()
})

/** `clearedAlpha` is what a cleared canvas reads back; drawn canvases read 255. */
function stubCanvas(clearedAlpha: number): void {
  let drawn = false
  const ctx = {
    font: '',
    direction: '',
    textBaseline: '',
    textAlign: '',
    fillStyle: '',
    clearRect: () => {
      drawn = false
    },
    fillText: () => {
      drawn = true
    },
    measureText: (t: string) => ({
      width: t.length * 5,
      fontBoundingBoxAscent: 8,
      fontBoundingBoxDescent: 2,
      actualBoundingBoxLeft: 0,
      actualBoundingBoxRight: t.length * 5,
      actualBoundingBoxAscent: 8,
      actualBoundingBoxDescent: 2,
    }),
    getImageData: (_x: number, _y: number, w: number, h: number) => {
      const data = new Uint8ClampedArray(w * h * 4)
      for (let i = 3; i < data.length; i += 4) data[i] = drawn ? 255 : clearedAlpha
      return { data }
    },
  }
  const real = document.createElement.bind(document)
  vi.spyOn(document, 'createElement').mockImplementation((tag: string, o?: ElementCreationOptions) => {
    if (tag !== 'canvas') return real(tag, o)
    return { width: 0, height: 0, getContext: () => ctx } as unknown as HTMLCanvasElement
  })
}

const item = (text: string) => ({ kind: 'text' as const, x: 40, y: 50, size_mm: 3, bold: false, text, gray: 0.2, align: 'left' as const })

async function run(makeMask: AssembleDeps['makeMask']) {
  const built: AssembleSpec[] = []
  const items = [item('Ab'), item('Cd')]
  const deps: AssembleDeps = {
    plan: () => ({ faces: [], uncovered: items.map((t, i) => ({ page: 0, item: i, text: t.text })) }),
    loadFonts: async () => [],
    makeMask,
    buildPdf: (spec) => {
      built.push(spec)
      return new Uint8Array([1])
    },
  }
  await assemblePdf(deps, { title: 'T', pages: [{ w_mm: 210, h_mm: 297, items: items.slice() }] }, [])
  return { out: built[0].pages[0].items, items }
}

describe('mask canvas canary', () => {
  it('a canvas that returns alpha for a cleared canvas leaves every item as text', async () => {
    stubCanvas(255)
    const { out, items } = await run(createMaskMaker())
    expect(out).toEqual(items)
  })

  it('a faithful canvas still makes masks', async () => {
    stubCanvas(0)
    const { out } = await run(createMaskMaker())
    expect(out.every((i) => i.kind === 'mask')).toBe(true)
  })
})
