/**
 * Oracle for work package F4, decision 21 of docs/design/pdf-fonts.md: font
 * loading for the PDF writer.
 *
 * Contract: new module `app/src/print/pdfFonts.ts` exporting
 *
 *   type PdfFace = 'sans' | 'arabic' | 'japanese'
 *   interface FaceNeed { face: PdfFace; bold: boolean }   // as in the plan JSON
 *   interface FontFile { face: PdfFace; bold: boolean; bytes: Uint8Array }
 *   type FontKey = 'sans-regular' | 'sans-bold' | 'arabic-regular' | 'arabic-bold'
 *   interface FontLoaderDeps {
 *     fetchFont(key: FontKey): Promise<Uint8Array>   // may reject
 *     expectedLengths: Record<FontKey, number>       // byte lengths from SOURCE.md
 *   }
 *   createFontLoader(deps: FontLoaderDeps):
 *     (faces: readonly FaceNeed[]) => Promise<FontFile[] | null>
 *   loadPdfFonts: ReturnType<typeof createFontLoader>
 *     // the real one: `new URL('../assets/pdf-fonts/...', import.meta.url)`
 *     // and fetch, with the real SOURCE.md lengths. Not tested here.
 *
 * Rules: a fetched file is accepted only if its first four bytes are the
 * TrueType header 00 01 00 00 and its length equals expectedLengths[key]. The
 * loader resolves to the files in the order of `faces`, or to null when any
 * face fails (rejects, wrong header, wrong length); it never rejects. A
 * successful file is kept for the loader's lifetime. Concurrent callers for
 * one key share one in-flight fetch. A failure is not cached: the next call
 * fetches again.
 *
 * The Japanese face has a second source (docs/design/japanese-pdf-font.md
 * D13, D14), `createJapaneseFontSource`: the desktop's installed font, read
 * by token. The bundled loader above does not change for it.
 */
import { describe, expect, it, vi } from 'vitest'
import { createFontLoader, createJapaneseFontSource, type FontKey } from './pdfFonts'

const LEN: Record<FontKey, number> = { 'sans-regular': 16, 'sans-bold': 20, 'arabic-regular': 24, 'arabic-bold': 28 }

function ttf(len: number, fill = 7): Uint8Array {
  const b = new Uint8Array(len).fill(fill)
  b.set([0, 1, 0, 0], 0)
  return b
}

function deferred<T>() {
  let resolve!: (v: T) => void
  let reject!: (e: unknown) => void
  const promise = new Promise<T>((res, rej) => {
    resolve = res
    reject = rej
  })
  return { promise, resolve, reject }
}

function harness(over: Partial<Record<FontKey, () => Promise<Uint8Array>>> = {}) {
  const calls: FontKey[] = []
  const load = createFontLoader({
    expectedLengths: LEN,
    fetchFont: (key) => {
      calls.push(key)
      const f = over[key]
      return f !== undefined ? f() : Promise.resolve(ttf(LEN[key]))
    },
  })
  return { calls, load }
}

describe('pdfFonts loader (decision 21)', () => {
  it('returns each requested face with its bytes, in request order', async () => {
    const { load } = harness()
    const out = await load([
      { face: 'arabic', bold: false },
      { face: 'sans', bold: true },
    ])
    expect(out).not.toBeNull()
    expect(out!.map((f) => [f.face, f.bold, f.bytes.length])).toEqual([
      ['arabic', false, 24],
      ['sans', true, 20],
    ])
  })

  it('returns an empty list for no faces without fetching', async () => {
    const { load, calls } = harness()
    expect(await load([])).toEqual([])
    expect(calls).toEqual([])
  })

  it('keeps a loaded file for the page lifetime', async () => {
    const { load, calls } = harness()
    await load([{ face: 'sans', bold: false }])
    await load([{ face: 'sans', bold: false }])
    expect(calls).toEqual(['sans-regular'])
  })

  it('shares one in-flight fetch between concurrent callers', async () => {
    const d = deferred<Uint8Array>()
    const { load, calls } = harness({ 'sans-regular': () => d.promise })
    const a = load([{ face: 'sans', bold: false }])
    const b = load([{ face: 'sans', bold: false }])
    d.resolve(ttf(LEN['sans-regular']))
    const [ra, rb] = await Promise.all([a, b])
    expect(calls).toEqual(['sans-regular'])
    expect(ra).not.toBeNull()
    expect(rb).not.toBeNull()
    expect(ra![0].bytes).toEqual(rb![0].bytes)
  })

  it('resolves to null, not a rejection, when a fetch fails', async () => {
    const { load } = harness({ 'arabic-regular': () => Promise.reject(new Error('offline')) })
    expect(
      await load([
        { face: 'sans', bold: false },
        { face: 'arabic', bold: false },
      ]),
    ).toBeNull()
  })

  it('does not cache a failure: the next call fetches again and succeeds', async () => {
    let n = 0
    const { load, calls } = harness({
      'sans-regular': () => (n++ === 0 ? Promise.reject(new Error('offline')) : Promise.resolve(ttf(LEN['sans-regular']))),
    })
    expect(await load([{ face: 'sans', bold: false }])).toBeNull()
    const again = await load([{ face: 'sans', bold: false }])
    expect(again).not.toBeNull()
    expect(calls).toEqual(['sans-regular', 'sans-regular'])
  })

  it('rejects a file that lacks the TrueType header (an HTML fallback page)', async () => {
    const html = new TextEncoder().encode('<!DOCTYPE html>'.padEnd(LEN['sans-regular'], ' '))
    const { load } = harness({ 'sans-regular': () => Promise.resolve(html) })
    expect(await load([{ face: 'sans', bold: false }])).toBeNull()
  })

  it('rejects a CFF-flavored header (OTTO)', async () => {
    const b = ttf(LEN['sans-regular'])
    b.set([0x4f, 0x54, 0x54, 0x4f], 0)
    const { load } = harness({ 'sans-regular': () => Promise.resolve(b) })
    expect(await load([{ face: 'sans', bold: false }])).toBeNull()
  })

  it('rejects a file of the wrong byte length, long or short', async () => {
    for (const len of [LEN['sans-bold'] - 1, LEN['sans-bold'] + 1]) {
      const { load } = harness({ 'sans-bold': () => Promise.resolve(ttf(len)) })
      expect(await load([{ face: 'sans', bold: true }])).toBeNull()
    }
  })

  it('does not cache a rejected file either', async () => {
    let n = 0
    const { load, calls } = harness({
      'sans-bold': () => Promise.resolve(n++ === 0 ? ttf(3) : ttf(LEN['sans-bold'])),
    })
    expect(await load([{ face: 'sans', bold: true }])).toBeNull()
    expect(await load([{ face: 'sans', bold: true }])).not.toBeNull()
    expect(calls).toEqual(['sans-bold', 'sans-bold'])
  })

  it('keeps faces that did load when another fails, without refetching them', async () => {
    let n = 0
    const { load, calls } = harness({
      'arabic-bold': () => (n++ === 0 ? Promise.reject(new Error('x')) : Promise.resolve(ttf(LEN['arabic-bold']))),
    })
    const faces = [
      { face: 'sans' as const, bold: false },
      { face: 'arabic' as const, bold: true },
    ]
    expect(await load(faces)).toBeNull()
    expect(await load(faces)).not.toBeNull()
    expect(calls.filter((k) => k === 'sans-regular')).toHaveLength(1)
  })
})

describe('the Japanese font source', () => {
  const sfnt = (tag: number[], fill: number) => {
    const b = new Uint8Array(12).fill(fill)
    b.set(tag, 0)
    return b
  }
  const TTF = sfnt([0, 1, 0, 0], 1)
  const OTTO = sfnt([0x4f, 0x54, 0x54, 0x4f], 2)

  type Find = () => Promise<unknown>
  const two: Find = async () => ({ regular: 'r', bold: 'b' })

  /** A source over a fake shell; `finds` answer the lookups in order, the last one repeating. */
  function source(finds: Find[] = [two], files: Record<string, Uint8Array> = { r: OTTO, b: TTF }, desktop = true) {
    const calls: string[] = []
    let n = 0
    const load = createJapaneseFontSource({
      desktop,
      invoke: (cmd, args) => {
        if (cmd === 'find_pdf_japanese_fonts') {
          calls.push('find')
          return finds[Math.min(n++, finds.length - 1)]()
        }
        if (cmd === 'read_font_file') {
          const token = String(args?.token)
          calls.push(`read ${token}`)
          return Promise.resolve(files[token].slice().buffer)
        }
        return Promise.reject(new Error(`unknown command ${cmd}`))
      },
    })
    return { load, calls }
  }

  it('the web asks nothing', async () => {
    const { load, calls } = source([two], {}, false)
    expect(await load()).toBeNull()
    expect(calls).toEqual([])
  })

  it('reads both tokens; CFF and TrueType headers are accepted', async () => {
    const { load, calls } = source()
    expect(await load()).toEqual({ regular: OTTO, bold: TTF })
    expect([...calls].sort()).toEqual(['find', 'read b', 'read r'])
  })

  it('a regular-only answer reads one file', async () => {
    const { load, calls } = source([async () => ({ regular: 'r', bold: null })])
    expect(await load()).toEqual({ regular: OTTO, bold: null })
    expect(calls).toEqual(['find', 'read r'])
  })

  it('a file with neither header is not a font', async () => {
    const { load, calls } = source([two], { r: new TextEncoder().encode('<!DOCTYPE html>'), b: TTF })
    expect(await load()).toBeNull()
    expect(calls).toContain('read r')
  })

  it('keeps a successful answer for the page lifetime', async () => {
    const { load, calls } = source()
    const first = await load()
    expect(first).not.toBeNull()
    expect(await load()).toEqual(first)
    expect(calls).toHaveLength(3)
  })

  it('keeps a completed "none" too', async () => {
    const { load, calls } = source([async () => null])
    expect(await load()).toBeNull()
    expect(await load()).toBeNull()
    expect(calls).toEqual(['find'])
  })

  it.each<[string, Find]>([
    ['a throw', () => Promise.reject(new Error('scan failed'))],
    ['an unknown command', () => Promise.reject('Command find_pdf_japanese_fonts not found')],
  ])('%s is none for this print and is not kept', async (_what, fail) => {
    const { load, calls } = source([fail, two])
    expect(await load()).toBeNull()
    expect(await load()).not.toBeNull()
    expect(calls.filter((c) => c === 'find')).toHaveLength(2)
  })

  it('a lookup still pending after 20 seconds is none and is not kept', async () => {
    vi.useFakeTimers()
    try {
      const { load, calls } = source([() => new Promise<never>(() => {}), two])
      let settled: unknown = 'pending'
      void load().then((v) => (settled = v))
      await vi.advanceTimersByTimeAsync(19_000)
      expect(settled).toBe('pending')
      await vi.advanceTimersByTimeAsync(1_500)
      expect(settled).toBeNull()
      expect(await load()).not.toBeNull()
      expect(calls.filter((c) => c === 'find')).toHaveLength(2)
    } finally {
      vi.useRealTimers()
    }
  })
})
