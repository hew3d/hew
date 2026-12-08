// @vitest-environment jsdom
/**
 * Review fixes for the PDF font work (docs/design/pdf-fonts.md decisions 19,
 * 20, 21 and 26): the printed date keeps the UI's numbering system and
 * refreshes with the plan context, mask images hold ink that overhangs the
 * advance and fit the browser's canvas limits, and a font fetch that never
 * settles cannot block Save PDF.
 */
import { act, createElement } from 'react'
import { createRoot } from 'react-dom/client'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { todayText } from './todayText'
import { makeMask } from './pdfMask'
import { assemblePdf, type AssembleDeps, type AssembleSpec } from './assemblePdf'
import { createFontLoader, type FontKey } from './pdfFonts'
import { usePlanContext } from './usePrintController'
import type { PrintPlanContext } from './printJob'
import type { LengthFormat } from '../settings/units'

afterEach(() => {
  vi.restoreAllMocks()
  vi.useRealTimers()
})

// ---- F10: the date keeps the UI locale's numbering system ----------------

describe('todayText keeps the UI numbering override (decision 26)', () => {
  const NOW = new Date(2026, 11, 7, 12, 0, 0)
  it('an Arabic browser locale still prints Western digits when the UI asks for them', () => {
    const s = todayText(NOW, 'ar-u-nu-latn', ['en-US', 'ar-EG'])
    expect(s).not.toMatch(/[٠-٩۰-۹]/)
    expect(s).toContain('2026')
    expect(s).toBe(new Intl.DateTimeFormat('ar-EG-u-nu-latn', { year: 'numeric', month: 'short', day: 'numeric' }).format(NOW))
  })
  it('leaves a locale without an override alone', () => {
    expect(todayText(NOW, 'en', ['en-GB'])).toBe('7 Dec 2026')
    expect(todayText(NOW, 'de', ['de-AT'])).toBe(new Intl.DateTimeFormat('de-AT', { year: 'numeric', month: 'short', day: 'numeric' }).format(NOW))
  })
})

// ---- F11 / F12: mask canvas ---------------------------------------------

interface FakeCanvasLog {
  sizes: { w: number; h: number }[]
  fills: { x: number; y: number; w: number; h: number }[]
}

/** Browsers hand back a canvas that draws nothing past these (Safari's area cap is the strictest). */
const BROWSER_MAX_SIDE = 32767
const BROWSER_MAX_AREA = 16_777_216

/**
 * A stand-in for a 2D canvas. Metrics scale with the font's px size: the
 * advance is 0.5 em per character, the font box 0.8 em up and 0.2 em down,
 * and the ink overhangs by `overhang` em on the left and right and 0.1 em
 * above and below the font box. The canvas returns blank pixels past the
 * browser limits, as a real one does.
 */
function fakeCanvas(overhang = 0.15, blankAlways = false): FakeCanvasLog {
  const log: FakeCanvasLog = { sizes: [], fills: [] }
  const realCreate = document.createElement.bind(document)
  vi.spyOn(document, 'createElement').mockImplementation(((tag: string) => {
    if (tag !== 'canvas') return realCreate(tag)
    const canvas = {
      _w: 300,
      _h: 150,
      get width() {
        return this._w
      },
      set width(v: number) {
        this._w = v
        log.sizes.push({ w: this._w, h: this._h })
      },
      get height() {
        return this._h
      },
      set height(v: number) {
        this._h = v
        log.sizes.push({ w: this._w, h: this._h })
      },
      getContext() {
        const ctx = {
          font: '10px sans-serif',
          direction: 'ltr',
          textBaseline: 'alphabetic',
          textAlign: 'left',
          fillStyle: '#000',
          measureText(text: string) {
            const em = Number(/([\d.]+)px/.exec(ctx.font)?.[1] ?? '10')
            const width = 0.5 * em * text.length
            return {
              width,
              fontBoundingBoxAscent: 0.8 * em,
              fontBoundingBoxDescent: 0.2 * em,
              actualBoundingBoxLeft: overhang * em,
              actualBoundingBoxRight: width + overhang * em,
              actualBoundingBoxAscent: 0.9 * em,
              actualBoundingBoxDescent: 0.3 * em,
            }
          },
          fillText(_t: string, x: number, y: number) {
            log.fills.push({ x, y, w: canvas._w, h: canvas._h })
          },
          getImageData(_x: number, _y: number, w: number, h: number) {
            const tooBig = canvas._w > BROWSER_MAX_SIDE || canvas._h > BROWSER_MAX_SIDE || canvas._w * canvas._h > BROWSER_MAX_AREA
            const data = new Uint8ClampedArray(w * h * 4)
            if (!tooBig && !blankAlways) for (let i = 3; i < data.length; i += 4) data[i] = 255
            return { data }
          },
        }
        return ctx
      },
    }
    return canvas as unknown as HTMLCanvasElement
  }) as typeof document.createElement)
  return log
}

function textItem(text: string, extra: Record<string, unknown> = {}) {
  return { kind: 'text' as const, x: 40, y: 50, size_mm: 3, bold: false, text, gray: 0.2, align: 'left' as const, ...extra }
}

/** The page spec after assembly with one uncovered string, using the real makeMask. */
async function assembled(item: ReturnType<typeof textItem>) {
  const built: AssembleSpec[] = []
  const deps: AssembleDeps = {
    plan: () => ({ faces: [], uncovered: [{ page: 0, item: 0, text: item.text }] }),
    loadFonts: async () => [],
    makeMask,
    buildPdf: (spec) => {
      built.push(spec)
      return new Uint8Array([1])
    },
  }
  await assemblePdf(deps, { title: 'T', pages: [{ w_mm: 210, h_mm: 297, items: [item] }] }, [])
  return built[0].pages[0].items[0] as { x: number; y: number; align: 'left' | 'center' | 'right'; rotate: number; w: number; ascent: number; descent: number; px_w: number; px_h: number }
}

/** Where the writer puts the image's left edge on the baseline (crates/pdfwrite Item::Mask), in page mm. */
function boxLeft(m: { x: number; y: number; align: string; rotate: number; w: number }) {
  const shift = m.align === 'left' ? 0 : m.align === 'center' ? m.w / 2 : m.w
  const r = (m.rotate * Math.PI) / 180
  return { x: m.x - shift * Math.cos(r), y: m.y - shift * Math.sin(r) }
}

describe('makeMask holds ink outside the advance and the font box (F11)', () => {
  it('the canvas has room for the overhang on every side', () => {
    const log = fakeCanvas(0.15)
    makeMask(textItem('Ab'))
    const f = log.fills[log.fills.length - 1]
    const em = 3 * (600 / 25.4)
    expect(f.x - 0.15 * em).toBeGreaterThanOrEqual(0)
    expect(f.x + 0.5 * em * 2 + 0.15 * em).toBeLessThanOrEqual(f.w)
    expect(f.y - 0.9 * em).toBeGreaterThanOrEqual(0)
    expect(f.y + 0.3 * em).toBeLessThanOrEqual(f.h)
  })

  for (const align of ['left', 'center', 'right'] as const) {
    for (const rotate of [0, 90, 30]) {
      it(`the pen origin lands where the text item's would (align ${align}, rotate ${rotate})`, async () => {
        const log = fakeCanvas(0.15)
        const item = textItem('Abc', { align, rotate })
        const m = await assembled(item)
        const f = log.fills[log.fills.length - 1]
        const pxPerMm = m.px_w / m.w
        // The baseline row of the image sits at the box's ascent.
        expect(m.ascent * (m.px_h / (m.ascent + m.descent))).toBeCloseTo(f.y, 6)
        // Along the baseline: the image's left edge plus the pen's offset in it.
        const r = (rotate * Math.PI) / 180
        const left = boxLeft(m)
        const pen = { x: left.x + (f.x / pxPerMm) * Math.cos(r), y: left.y + (f.x / pxPerMm) * Math.sin(r) }
        const advanceMm = 0.5 * 3 * 3 // 0.5 em per char, 3 chars, 3 mm em
        const s = align === 'left' ? 0 : align === 'center' ? advanceMm / 2 : advanceMm
        expect(pen.x).toBeCloseTo(item.x - s * Math.cos(r), 6)
        expect(pen.y).toBeCloseTo(item.y - s * Math.sin(r), 6)
      })
    }
  }
})

describe('makeMask fits the browser canvas limits (F12)', () => {
  it('a very long string lowers its resolution to fit, keeping its size in mm', async () => {
    const log = fakeCanvas(0.15)
    const item = textItem('x'.repeat(4000))
    const m = await assembled(item)
    for (const s of log.sizes) {
      expect(s.w).toBeLessThanOrEqual(BROWSER_MAX_SIDE)
      expect(s.h).toBeLessThanOrEqual(BROWSER_MAX_SIDE)
      expect(s.w * s.h).toBeLessThanOrEqual(BROWSER_MAX_AREA)
    }
    // Real mm: the advance is 0.5 em × 4000 at 3 mm, plus the overhang padding.
    expect(m.w).toBeGreaterThanOrEqual(6000)
    expect(m.w).toBeLessThan(6000 + 3)
    expect(m.px_w).toBeGreaterThan(0)
  })

  it('makeMask never returns a blank mask for a string with ink', () => {
    fakeCanvas(0.15, true)
    expect(() => makeMask(textItem('Ab'))).toThrow()
  })

  it('a canvas that draws nothing keeps the original text item, and Save PDF still succeeds', async () => {
    fakeCanvas(0.15, true)
    const item = textItem('Ab')
    const built: AssembleSpec[] = []
    const deps: AssembleDeps = {
      plan: () => ({ faces: [], uncovered: [{ page: 0, item: 0, text: item.text }] }),
      loadFonts: async () => [],
      makeMask,
      buildPdf: (spec) => {
        built.push(spec)
        return new Uint8Array([1])
      },
    }
    await expect(assemblePdf(deps, { title: 'T', pages: [{ w_mm: 210, h_mm: 297, items: [item] }] }, [])).resolves.toEqual(new Uint8Array([1]))
    expect(built[0].pages[0].items[0]).toEqual(item)
  })

  it('with fonts loaded, a failed mask also keeps the original text item', async () => {
    const item = textItem('Ab')
    const built: AssembleSpec[] = []
    const deps: AssembleDeps = {
      plan: () => ({ faces: [{ face: 'sans', bold: false }], uncovered: [{ page: 0, item: 0, text: item.text }] }),
      loadFonts: async () => [{ face: 'sans', bold: false, bytes: new Uint8Array([1]) }],
      makeMask: () => {
        throw new Error('blank canvas')
      },
      buildPdf: (spec) => {
        built.push(spec)
        return new Uint8Array([1])
      },
    }
    await expect(assemblePdf(deps, { title: 'T', pages: [{ w_mm: 210, h_mm: 297, items: [item] }] }, [])).resolves.toEqual(new Uint8Array([1]))
    expect(built).toHaveLength(1)
    expect(built[0].fonts?.length).toBe(1)
    expect(built[0].pages[0].items[0]).toEqual(item)
  })
})

// ---- second plan call throws: decision 19 step 6 ----------------------------

describe('assemblePdf falls back when the second plan call throws (decision 19 step 6)', () => {
  it('builds with no fonts and the step-1 uncovered strings', async () => {
    const item = textItem('Ab')
    const built: AssembleSpec[] = []
    let calls = 0
    const deps: AssembleDeps = {
      plan: () => {
        calls++
        if (calls === 2) throw new Error('plan failed')
        return { faces: [{ face: 'sans', bold: false }], uncovered: [{ page: 0, item: 0, text: item.text }] }
      },
      loadFonts: async () => [{ face: 'sans', bold: false, bytes: new Uint8Array([1]) }],
      makeMask: () => ({ w: 2, ascent: 1, descent: 0.5, px_w: 1, px_h: 1, alpha: new Uint8Array([255]) }),
      buildPdf: (spec) => {
        built.push(spec)
        return new Uint8Array([1])
      },
    }
    await expect(assemblePdf(deps, { title: 'T', pages: [{ w_mm: 210, h_mm: 297, items: [item] }] }, [])).resolves.toEqual(new Uint8Array([1]))
    expect(calls).toBe(2)
    expect(built).toHaveLength(1)
    expect(built[0].fonts ?? []).toEqual([])
    expect((built[0].pages[0].items[0] as { kind: string }).kind).toBe('mask')
  })
})

// ---- F13: the date refreshes with the plan context ------------------------

describe('usePlanContext refreshes the date when the context recomputes (F13)', () => {
  it('a later recompute after midnight shows the new day', async () => {
    vi.useFakeTimers({ toFake: ['Date'] })
    vi.setSystemTime(new Date(2026, 11, 7, 23, 59, 0))
    vi.spyOn(navigator, 'languages', 'get').mockReturnValue(['en-US'])
    ;(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true
    const seen: PrintPlanContext[] = []
    const format = {} as LengthFormat
    function Probe(props: { doc: string }) {
      seen.push(usePlanContext({ documentName: props.doc, sceneName: null, unitFormat: format, selectionName: null, uiLocale: 'en' }))
      return null
    }
    const root = createRoot(document.createElement('div'))
    await act(async () => {
      root.render(createElement(Probe, { doc: 'a.hew' }))
    })
    expect(seen[seen.length - 1].dateText).toBe('Dec 7, 2026')
    vi.setSystemTime(new Date(2026, 11, 8, 0, 1, 0))
    await act(async () => {
      root.render(createElement(Probe, { doc: 'b.hew' }))
    })
    expect(seen[seen.length - 1].dateText).toBe('Dec 8, 2026')
    expect(seen[seen.length - 1].documentName).toBe('b.hew')
    // An unchanged context keeps its identity (the plan memo depends on it).
    const before = seen[seen.length - 1]
    await act(async () => {
      root.render(createElement(Probe, { doc: 'b.hew' }))
    })
    expect(seen[seen.length - 1]).toBe(before)
    await act(async () => {
      root.unmount()
    })
  })
})

// ---- F14: a font fetch that never settles ---------------------------------

describe('font loader times out a fetch that never settles (F14)', () => {
  const LEN: Record<FontKey, number> = { 'sans-regular': 16, 'sans-bold': 20, 'arabic-regular': 24, 'arabic-bold': 28 }
  const ttf = (len: number) => {
    const b = new Uint8Array(len).fill(7)
    b.set([0, 1, 0, 0], 0)
    return b
  }

  it('settles with failure after the timeout, aborts the fetch, and lets a later call fetch again', async () => {
    vi.useFakeTimers()
    let hang = true
    const signals: (AbortSignal | undefined)[] = []
    const load = createFontLoader({
      expectedLengths: LEN,
      fetchFont: (key, signal?: AbortSignal) => {
        signals.push(signal)
        return hang ? new Promise<Uint8Array>(() => {}) : Promise.resolve(ttf(LEN[key]))
      },
    })
    const first = load([{ face: 'sans', bold: false }])
    let settled: unknown = 'pending'
    void first.then((v) => (settled = v))
    await vi.advanceTimersByTimeAsync(19_000)
    expect(settled).toBe('pending')
    await vi.advanceTimersByTimeAsync(1_500)
    expect(settled).toBeNull()
    expect(signals[0]?.aborted).toBe(true)

    hang = false
    const second = await load([{ face: 'sans', bold: false }])
    expect(second).not.toBeNull()
    expect(signals.length).toBe(2)
  })
})

// ---- review round 3: underscore tags and writer-cleaned mask text ----------

describe('todayText accepts underscore tags (review 3a)', () => {
  const NOW = new Date(2026, 11, 7, 12, 0, 0)
  it('an underscore browser tag formats the date, not the ISO fallback', () => {
    expect(todayText(NOW, 'en', ['en_US'])).toBe('Dec 7, 2026')
    expect(todayText(NOW, 'de', ['de_AT'])).toBe(new Intl.DateTimeFormat('de-AT', { year: 'numeric', month: 'short', day: 'numeric' }).format(NOW))
  })
})

describe('makeMask measures and draws the writer-cleaned text (review 3b)', () => {
  /** A canvas that records every string handed to measureText and fillText. */
  function recordingCanvas(): string[] {
    const texts: string[] = []
    const realCreate = document.createElement.bind(document)
    vi.spyOn(document, 'createElement').mockImplementation(((tag: string) => {
      if (tag !== 'canvas') return realCreate(tag)
      let w = 300
      let h = 150
      const canvas = {
        get width() {
          return w
        },
        set width(v: number) {
          w = v
        },
        get height() {
          return h
        },
        set height(v: number) {
          h = v
        },
        getContext() {
          return {
            font: '',
            direction: 'ltr',
            textBaseline: 'alphabetic',
            textAlign: 'left',
            fillStyle: '#000',
            measureText(t: string) {
              texts.push(t)
              return {
                width: t.length,
                fontBoundingBoxAscent: 8,
                fontBoundingBoxDescent: 2,
                actualBoundingBoxLeft: 0,
                actualBoundingBoxRight: t.length,
                actualBoundingBoxAscent: 9,
                actualBoundingBoxDescent: 3,
              }
            },
            fillText(t: string) {
              texts.push(t)
            },
            getImageData(_x: number, _y: number, ww: number, hh: number) {
              return { data: new Uint8ClampedArray(ww * hh * 4).fill(255) }
            },
          }
        },
      }
      return canvas as unknown as HTMLCanvasElement
    }) as typeof document.createElement)
    return texts
  }

  it('tab, the other whitespace controls and line separators become spaces; other controls go', () => {
    const texts = recordingCanvas()
    makeMask(textItem('A\tB\u0007C\u2028D\u0085E'))
    expect(texts.length).toBeGreaterThan(0)
    for (const t of texts) expect(t).toBe('A BC D E')
  })
})
