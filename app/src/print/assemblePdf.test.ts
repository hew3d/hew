/**
 * Oracle for work package F4, decisions 19 and 20 of docs/design/pdf-fonts.md
 * (the app's order of work) and the state matrix of section 5.
 *
 * Contract: new module `app/src/print/assemblePdf.ts` exporting
 *
 *   type PdfFace = 'sans' | 'arabic' | 'japanese'
 *   interface FaceNeed { face: PdfFace; bold: boolean }
 *   interface Uncovered { page: number; item: number; text: string }  // zero-based
 *   interface TextPlan { faces: FaceNeed[]; uncovered: Uncovered[] }
 *   interface FontFile { face: PdfFace; bold: boolean; bytes: Uint8Array }
 *   interface AssembleTextItem { kind: 'text'; x; y; size_mm; bold; text; gray;
 *     align: 'left'|'center'|'right'; rotate?: number; builtin?: boolean }
 *   interface AssembleMaskItem { kind: 'mask'; x; y; align; rotate: number;
 *     w; ascent; descent; blob: number; px_w; px_h; gray }
 *     (key names are the wasm-api JSON keys: x, y, w, ascent, descent)
 *   interface AssembleSpec { title: string; pages: { w_mm; h_mm; items: any[] }[];
 *     fonts?: { face: PdfFace; bold: boolean; blob: number }[] }
 *   interface MaskImage { w: number; ascent: number; descent: number;
 *     px_w: number; px_h: number; alpha: Uint8Array }
 *   interface AssembleDeps {
 *     plan(spec: AssembleSpec, blobs: Uint8Array[]): TextPlan
 *     loadFonts(faces: FaceNeed[]): Promise<FontFile[] | null>   // null = any face failed
 *     makeMask(item: AssembleTextItem): MaskImage                // canvas drawing, decision 20
 *     buildPdf(spec: AssembleSpec, blobs: Uint8Array[]): Uint8Array
 *     loadJapanese?(): Promise<{ regular: Uint8Array; bold: Uint8Array | null } | null>
 *   }
 *   assemblePdf(deps, spec: AssembleSpec, blobs: Uint8Array[]): Promise<Uint8Array>
 *
 * assemblePdf never mutates `spec` or `blobs` as given. Fonts go into the
 * spec as `fonts` entries whose `blob` indexes the blobs array handed to
 * plan and build; a mask's `blob` indexes its alpha bytes the same way. A mask
 * item replaces the text item in place (same page, same index) and takes x, y,
 * align, rotate (0 when absent) and gray from the text item; w, ascent,
 * descent, px_w and px_h from makeMask. buildPdf's own errors propagate when
 * no fonts were passed. No error is surfaced for a font failure.
 *
 * docs/design/japanese-pdf-font.md D14 and D15: the Japanese face is never
 * asked of `loadFonts`; when the first plan lists it, `loadJapanese` is asked
 * and its answer becomes a regular and a bold `japanese` entry, one blob per
 * distinct file. A failed build that holds them is redone without them.
 */
import { describe, expect, it, vi, type Mock } from 'vitest'
import { assemblePdf, type AssembleDeps, type AssembleSpec, type FontFile, type TextPlan } from './assemblePdf'

const BYTES = new Uint8Array([9, 9, 9])
const sansReg: FontFile = { face: 'sans', bold: false, bytes: new Uint8Array([1, 1]) }
const arReg: FontFile = { face: 'arabic', bold: false, bytes: new Uint8Array([2, 2, 2]) }

function text(t: string, extra: Record<string, unknown> = {}) {
  return { kind: 'text', x: 10, y: 20, size_mm: 3, bold: false, text: t, gray: 0.25, align: 'left', ...extra }
}
function specOf(items: unknown[], extra: Record<string, unknown> = {}): AssembleSpec {
  return { title: 'T', pages: [{ w_mm: 210, h_mm: 297, items }], ...extra } as AssembleSpec
}
const noPlan: TextPlan = { faces: [], uncovered: [] }
const mask = { w: 12.5, ascent: 2.4, descent: 0.6, px_w: 4, px_h: 2, alpha: new Uint8Array(8).fill(255) }

type DepsMocks = { [K in keyof AssembleDeps]-?: Mock<NonNullable<AssembleDeps[K]>> }

function deps(over: Partial<AssembleDeps> = {}): DepsMocks {
  const d = {
    plan: vi.fn<AssembleDeps['plan']>(() => noPlan),
    loadFonts: vi.fn<AssembleDeps['loadFonts']>(async () => []),
    loadJapanese: vi.fn<NonNullable<AssembleDeps['loadJapanese']>>(async () => null),
    makeMask: vi.fn<AssembleDeps['makeMask']>(() => mask),
    buildPdf: vi.fn<AssembleDeps['buildPdf']>(() => BYTES),
    ...over,
  }
  return d as DepsMocks
}
const builtSpec = (d: ReturnType<typeof deps>, call = 0) => d.buildPdf.mock.calls[call][0]
const builtBlobs = (d: ReturnType<typeof deps>, call = 0) => d.buildPdf.mock.calls[call][1]

describe('assemblePdf, no font needed (steps 1, 2, 5, 6)', () => {
  it('plans once, loads nothing, builds once', async () => {
    const d = deps()
    const spec = specOf([text('Table Leg')])
    const out = await assemblePdf(d, spec, [])
    expect(out).toBe(BYTES)
    expect(d.plan).toHaveBeenCalledTimes(1)
    expect(d.loadFonts).not.toHaveBeenCalled()
    expect(d.makeMask).not.toHaveBeenCalled()
    expect(builtSpec(d).fonts ?? []).toEqual([])
    expect(builtSpec(d).pages[0].items).toEqual(spec.pages[0].items)
  })

  it('the first plan sees no fonts', async () => {
    const d = deps()
    await assemblePdf(d, specOf([text('A')]), [])
    expect(d.plan.mock.calls[0][0].fonts ?? []).toEqual([])
  })

  it('replaces step-1 uncovered strings with masks and keeps Helvetica for the rest', async () => {
    const d = deps({ plan: vi.fn(() => ({ faces: [], uncovered: [{ page: 0, item: 1, text: '日本語' }] })) })
    const jp = text('日本語', { x: 50, y: 60, align: 'right', rotate: 90, gray: 0.5 })
    await assemblePdf(d, specOf([text('Leg'), jp]), [new Uint8Array([5])])
    expect(d.loadFonts).not.toHaveBeenCalled()
    const items = builtSpec(d).pages[0].items as Record<string, unknown>[]
    expect(items[0].kind).toBe('text')
    expect(items[1]).toMatchObject({
      kind: 'mask', x: 50, y: 60, align: 'right', rotate: 90, gray: 0.5,
      w: 12.5, ascent: 2.4, descent: 0.6, px_w: 4, px_h: 2,
    })
    expect(d.makeMask).toHaveBeenCalledTimes(1)
    expect(d.makeMask.mock.calls[0][0]).toMatchObject({ text: '日本語' })
    const blobs = builtBlobs(d)
    expect(blobs[items[1].blob as number]).toBe(mask.alpha)
    expect(blobs[0]).toEqual(new Uint8Array([5]))
  })

  it('a mask for an unrotated item has rotate 0', async () => {
    const d = deps({ plan: vi.fn(() => ({ faces: [], uncovered: [{ page: 0, item: 0, text: 'x' }] })) })
    await assemblePdf(d, specOf([text('x')]), [])
    expect((builtSpec(d).pages[0].items[0] as { rotate: number }).rotate).toBe(0)
  })

  it('does not mutate the caller spec or blobs', async () => {
    const d = deps({ plan: vi.fn(() => ({ faces: [], uncovered: [{ page: 0, item: 0, text: 'x' }] })) })
    const spec = specOf([text('x')])
    const blobs = [new Uint8Array([1])]
    const before = JSON.stringify(spec)
    await assemblePdf(d, spec, blobs)
    expect(JSON.stringify(spec)).toBe(before)
    expect(blobs).toHaveLength(1)
  })
})

describe('assemblePdf, a font is needed and all faces load (steps 3 to 6)', () => {
  const faces = [{ face: 'sans' as const, bold: false }, { face: 'arabic' as const, bold: false }]
  function fontDeps(second: TextPlan) {
    let n = 0
    return deps({
      plan: vi.fn(() => (n++ === 0 ? { faces, uncovered: [{ page: 0, item: 0, text: 'first-plan' }] } : second)),
      loadFonts: vi.fn(async () => [sansReg, arReg]),
    })
  }

  it('plans twice and asks the loader for exactly the planned faces', async () => {
    const d = fontDeps({ faces, uncovered: [] })
    await assemblePdf(d, specOf([text('Привет')]), [])
    expect(d.plan).toHaveBeenCalledTimes(2)
    expect(d.loadFonts).toHaveBeenCalledTimes(1)
    expect(d.loadFonts.mock.calls[0][0]).toEqual(faces)
  })

  it('puts the fonts in the spec and their bytes at the blob indexes, for plan 2 and the build', async () => {
    const d = fontDeps({ faces, uncovered: [] })
    await assemblePdf(d, specOf([text('x')]), [new Uint8Array([7])])
    for (const [spec, blobs] of [d.plan.mock.calls[1], d.buildPdf.mock.calls[0]]) {
      expect(spec.fonts).toHaveLength(2)
      const byFace = Object.fromEntries(spec.fonts!.map((f) => [f.face, blobs[f.blob]]))
      expect(byFace.sans).toBe(sansReg.bytes)
      expect(byFace.arabic).toBe(arReg.bytes)
      expect(blobs[0]).toEqual(new Uint8Array([7]))
    }
  })

  it("uses the second plan's uncovered, not the first's", async () => {
    const d = fontDeps({ faces, uncovered: [{ page: 0, item: 1, text: 'cjk' }] })
    await assemblePdf(d, specOf([text('a'), text('cjk')]), [])
    const items = builtSpec(d).pages[0].items as { kind: string }[]
    expect(items.map((i) => i.kind)).toEqual(['text', 'mask'])
    expect(d.makeMask).toHaveBeenCalledTimes(1)
  })

  it('builds once on success, with fonts', async () => {
    const d = fontDeps({ faces, uncovered: [] })
    await assemblePdf(d, specOf([text('x')]), [])
    expect(d.buildPdf).toHaveBeenCalledTimes(1)
    expect(builtSpec(d).fonts).toHaveLength(2)
  })

  it('numbers masks across pages with a blob for each', async () => {
    const d = fontDeps({ faces, uncovered: [{ page: 0, item: 0, text: 'a' }, { page: 1, item: 0, text: 'b' }] })
    const spec = specOf([text('a')])
    spec.pages.push({ w_mm: 210, h_mm: 297, items: [text('b')] })
    d.makeMask.mockImplementation((it) => ({ ...mask, alpha: new Uint8Array([it.text === 'a' ? 1 : 2]) }))
    await assemblePdf(d, spec, [])
    const s = builtSpec(d)
    const blobs = builtBlobs(d)
    const a = s.pages[0].items[0] as { blob: number }
    const b = s.pages[1].items[0] as { blob: number }
    expect(blobs[a.blob][0]).toBe(1)
    expect(blobs[b.blob][0]).toBe(2)
    expect(a.blob).not.toBe(b.blob)
  })
})

describe('assemblePdf, a face fails to load (step 3)', () => {
  it('keeps the first uncovered, passes no fonts, and shows no error', async () => {
    const faces = [{ face: 'sans' as const, bold: false }]
    const d = deps({
      plan: vi.fn(() => ({ faces, uncovered: [{ page: 0, item: 1, text: 'Привет' }] })),
      loadFonts: vi.fn(async () => null),
    })
    const out = await assemblePdf(d, specOf([text('Leg'), text('Привет')]), [])
    expect(out).toBe(BYTES)
    expect(d.plan).toHaveBeenCalledTimes(1)
    expect(d.buildPdf).toHaveBeenCalledTimes(1)
    expect(builtSpec(d).fonts ?? []).toEqual([])
    const items = builtSpec(d).pages[0].items as { kind: string }[]
    expect(items.map((i) => i.kind)).toEqual(['text', 'mask'])
  })
})

describe('assemblePdf, the build fails (step 6)', () => {
  const faces = [{ face: 'sans' as const, bold: false }]
  const step1 = { faces, uncovered: [{ page: 0, item: 0, text: '日本' }] }
  const step4 = { faces, uncovered: [] }

  it('with fonts: redoes steps 5 and 6 once, no fonts, with the step-1 uncovered', async () => {
    let p = 0
    let b = 0
    const d = deps({
      plan: vi.fn(() => (p++ === 0 ? step1 : step4)),
      loadFonts: vi.fn(async () => [sansReg]),
      buildPdf: vi.fn(() => {
        if (b++ === 0) throw new Error('font parse')
        return BYTES
      }),
    })
    const spec = specOf([text('日本'), text('Leg')])
    const out = await assemblePdf(d, spec, [])
    expect(out).toBe(BYTES)
    expect(d.plan).toHaveBeenCalledTimes(2)
    expect(d.loadFonts).toHaveBeenCalledTimes(1)
    expect(d.buildPdf).toHaveBeenCalledTimes(2)
    expect(builtSpec(d, 0).fonts).toHaveLength(1)
    expect(builtSpec(d, 1).fonts ?? []).toEqual([])
    const items = builtSpec(d, 1).pages[0].items as { kind: string }[]
    expect(items.map((i) => i.kind)).toEqual(['mask', 'text'])
    expect(builtBlobs(d, 1).includes(sansReg.bytes)).toBe(false)
  })

  it('with fonts, when the retry fails too: that error propagates, no third build', async () => {
    const d = deps({
      plan: vi.fn(() => step1),
      loadFonts: vi.fn(async () => [sansReg]),
      buildPdf: vi.fn(() => {
        throw new Error('boom')
      }),
    })
    await expect(assemblePdf(d, specOf([text('日本')]), [])).rejects.toThrow('boom')
    expect(d.buildPdf).toHaveBeenCalledTimes(2)
  })

  it('without fonts: the error propagates and nothing is retried', async () => {
    const d = deps({
      buildPdf: vi.fn(() => {
        throw new Error('BadPdfSpec: x')
      }),
    })
    await expect(assemblePdf(d, specOf([text('Leg')]), [])).rejects.toThrow('BadPdfSpec: x')
    expect(d.buildPdf).toHaveBeenCalledTimes(1)
  })

  it('after a failed font load: the error propagates, nothing is retried', async () => {
    const d = deps({
      plan: vi.fn(() => ({ faces, uncovered: [] })),
      loadFonts: vi.fn(async () => null),
      buildPdf: vi.fn(() => {
        throw new Error('nope')
      }),
    })
    await expect(assemblePdf(d, specOf([text('x')]), [])).rejects.toThrow('nope')
    expect(d.buildPdf).toHaveBeenCalledTimes(1)
  })
})

describe('assemblePdf, the Japanese face (japanese-pdf-font.md D14, D15)', () => {
  const sansNeed = { face: 'sans' as const, bold: false }
  const jpNeed = { face: 'japanese' as const, bold: false }
  const faces = [sansNeed, jpNeed]
  const regular = new Uint8Array([3, 3, 3])
  const boldBytes = new Uint8Array([4, 4, 4, 4])
  const step1 = { faces, uncovered: [{ page: 0, item: 0, text: '日本' }] }

  /** A plan that covers Japanese only when the spec holds a Japanese font. */
  const planning = () =>
    vi.fn<AssembleDeps['plan']>((spec) => ({
      faces,
      uncovered: spec.fonts?.some((f) => f.face === 'japanese') ? [] : step1.uncovered,
    }))
  const kinds = (spec: AssembleSpec) => (spec.pages[0].items as { kind: string }[]).map((i) => i.kind)
  const fontsOf = (spec: AssembleSpec, face: string) => (spec.fonts ?? []).filter((f) => f.face === face)

  function jpDeps(over: Partial<AssembleDeps> = {}) {
    return deps({
      plan: planning(),
      loadFonts: vi.fn(async () => [sansReg]),
      loadJapanese: vi.fn(async () => ({ regular, bold: boldBytes })),
      ...over,
    })
  }

  it('asks the second source once, and the bundled loader for the other faces only', async () => {
    const d = jpDeps()
    await assemblePdf(d, specOf([text('日本')]), [])
    expect(d.loadJapanese).toHaveBeenCalledTimes(1)
    expect(d.loadFonts).toHaveBeenCalledTimes(1)
    expect(d.loadFonts.mock.calls[0][0]).toEqual([sansNeed])
  })

  it('does not ask when the plan lists no Japanese face', async () => {
    const d = jpDeps({ plan: vi.fn(() => ({ faces: [sansNeed], uncovered: [] })) })
    await assemblePdf(d, specOf([text('Привет')]), [])
    expect(d.loadJapanese).not.toHaveBeenCalled()
  })

  it('gives the writer a regular and a bold Japanese font with their bytes', async () => {
    const d = jpDeps()
    await assemblePdf(d, specOf([text('日本')]), [new Uint8Array([7])])
    const spec = builtSpec(d)
    const blobs = builtBlobs(d)
    const jp = fontsOf(spec, 'japanese').sort((a, b) => Number(a.bold) - Number(b.bold))
    expect(jp.map((f) => f.bold)).toEqual([false, true])
    expect(blobs[jp[0].blob]).toBe(regular)
    expect(blobs[jp[1].blob]).toBe(boldBytes)
    expect(blobs[fontsOf(spec, 'sans')[0].blob]).toBe(sansReg.bytes)
    expect(blobs[0]).toEqual(new Uint8Array([7]))
    expect(kinds(spec)).toEqual(['text'])
  })

  it('a regular-only answer is two Japanese fonts on one blob', async () => {
    const d = jpDeps({ loadJapanese: vi.fn(async () => ({ regular, bold: null })) })
    await assemblePdf(d, specOf([text('日本')]), [])
    const jp = fontsOf(builtSpec(d), 'japanese')
    expect(jp.map((f) => f.bold).sort()).toEqual([false, true])
    expect(jp[0].blob).toBe(jp[1].blob)
    expect(builtBlobs(d).filter((b) => b === regular)).toHaveLength(1)
  })

  it('with no Japanese font the bundled faces stay and the Japanese item is an image', async () => {
    const d = jpDeps({ loadJapanese: vi.fn(async () => null) })
    await assemblePdf(d, specOf([text('日本'), text('Leg')]), [])
    expect(d.loadJapanese).toHaveBeenCalledTimes(1)
    expect(d.loadFonts.mock.calls[0][0]).toEqual([sansNeed])
    expect(fontsOf(builtSpec(d), 'japanese')).toEqual([])
    expect(fontsOf(builtSpec(d), 'sans')).toHaveLength(1)
    expect(kinds(builtSpec(d))).toEqual(['mask', 'text'])
  })

  it('a build that fails with the Japanese font is redone without it, keeping the others', async () => {
    const d = jpDeps({
      buildPdf: vi.fn((spec: AssembleSpec) => {
        if (spec.fonts?.some((f) => f.face === 'japanese')) throw new Error('font parse')
        return BYTES
      }),
    })
    const out = await assemblePdf(d, specOf([text('日本'), text('Leg')]), [])
    expect(out).toBe(BYTES)
    expect(d.buildPdf).toHaveBeenCalledTimes(2)
    expect(d.plan).toHaveBeenCalledTimes(3)
    expect(fontsOf(builtSpec(d, 0), 'japanese')).toHaveLength(2)
    expect(fontsOf(builtSpec(d, 1), 'japanese')).toEqual([])
    expect(fontsOf(builtSpec(d, 1), 'sans')).toHaveLength(1)
    expect(kinds(builtSpec(d, 1))).toEqual(['mask', 'text'])
    expect(d.plan.mock.calls[2][0].fonts).toEqual(builtSpec(d, 1).fonts)
  })

  it('when that build fails too, the last one has no fonts at all', async () => {
    const d = jpDeps({
      buildPdf: vi.fn((spec: AssembleSpec) => {
        if (spec.fonts !== undefined && spec.fonts.length > 0) throw new Error('font parse')
        return BYTES
      }),
    })
    const out = await assemblePdf(d, specOf([text('日本')]), [])
    expect(out).toBe(BYTES)
    expect(d.buildPdf).toHaveBeenCalledTimes(3)
    expect(fontsOf(builtSpec(d, 1), 'japanese')).toEqual([])
    expect(fontsOf(builtSpec(d, 1), 'sans')).toHaveLength(1)
    expect(builtSpec(d, 2).fonts ?? []).toEqual([])
    expect(kinds(builtSpec(d, 2))).toEqual(['mask'])
  })
})
