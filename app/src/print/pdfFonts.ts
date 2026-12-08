/**
 * Font loading for the PDF writer (docs/design/pdf-fonts.md decision 21).
 * The four Noto files are bundled assets, fetched by URL as
 * `text/fontSources.ts` does. A file is used only if it has the TrueType
 * header and the byte length recorded in its `SOURCE.md`; a good file is
 * kept for the page's lifetime, concurrent callers share one in-flight
 * fetch, and a failure is never cached.
 */
import type { FaceNeed, FontFile } from './assemblePdf'

export type FontKey = 'sans-regular' | 'sans-bold' | 'arabic-regular' | 'arabic-bold'

export interface FontLoaderDeps {
  /** `signal` aborts when the fetch has run past the loader's timeout. */
  fetchFont(key: FontKey, signal?: AbortSignal): Promise<Uint8Array>
  expectedLengths: Record<FontKey, number>
  /** A fetch still pending after this long counts as failed. Default 20 s. */
  timeoutMs?: number
}

const FETCH_TIMEOUT_MS = 20_000

const keyOf = (n: FaceNeed): FontKey => `${n.face}-${n.bold ? 'bold' : 'regular'}`

export function createFontLoader(deps: FontLoaderDeps): (faces: readonly FaceNeed[]) => Promise<FontFile[] | null> {
  const kept = new Map<FontKey, Uint8Array>()
  const inflight = new Map<FontKey, Promise<Uint8Array | null>>()

  // A fetch that never settles would otherwise stay the shared in-flight
  // promise and hold every later Save PDF; the timeout turns it into an
  // ordinary failure, which is not cached (decision 19 step 3 then applies).
  const fetchChecked = async (key: FontKey): Promise<Uint8Array | null> => {
    const abort = new AbortController()
    let timer: ReturnType<typeof setTimeout> | undefined
    const timedOut = new Promise<null>((resolve) => {
      timer = setTimeout(() => {
        abort.abort()
        resolve(null)
      }, deps.timeoutMs ?? FETCH_TIMEOUT_MS)
    })
    const fetched = (async (): Promise<Uint8Array | null> => {
      try {
        const b = await deps.fetchFont(key, abort.signal)
        const ok = b.length === deps.expectedLengths[key] && b[0] === 0 && b[1] === 1 && b[2] === 0 && b[3] === 0
        return ok ? b : null
      } catch {
        return null
      }
    })()
    try {
      return await Promise.race([fetched, timedOut])
    } finally {
      clearTimeout(timer)
    }
  }

  const get = (key: FontKey): Promise<Uint8Array | null> => {
    const have = kept.get(key)
    if (have !== undefined) return Promise.resolve(have)
    let p = inflight.get(key)
    if (p === undefined) {
      p = fetchChecked(key).then((b) => {
        inflight.delete(key)
        if (b !== null) kept.set(key, b)
        return b
      })
      inflight.set(key, p)
    }
    return p
  }

  return async (faces) => {
    const got = await Promise.all(faces.map((f) => get(keyOf(f))))
    const out: FontFile[] = []
    for (let i = 0; i < faces.length; i++) {
      const bytes = got[i]
      if (bytes === null) return null
      out.push({ face: faces[i].face, bold: faces[i].bold, bytes })
    }
    return out
  }
}

/** Byte lengths from the `SOURCE.md` beside each file under `assets/pdf-fonts/`. */
const EXPECTED_LENGTHS: Record<FontKey, number> = {
  'sans-regular': 431364,
  'sans-bold': 432376,
  'arabic-regular': 142140,
  'arabic-bold': 141852,
}

function fontUrl(key: FontKey): URL {
  switch (key) {
    case 'sans-regular':
      // oxlint-disable-next-line lingui/no-unlocalized-strings -- asset path
      return new URL('../assets/pdf-fonts/noto-sans/NotoSans-Regular.ttf', import.meta.url)
    case 'sans-bold':
      // oxlint-disable-next-line lingui/no-unlocalized-strings -- asset path
      return new URL('../assets/pdf-fonts/noto-sans/NotoSans-Bold.ttf', import.meta.url)
    case 'arabic-regular':
      // oxlint-disable-next-line lingui/no-unlocalized-strings -- asset path
      return new URL('../assets/pdf-fonts/noto-sans-arabic/NotoSansArabic-Regular.ttf', import.meta.url)
    case 'arabic-bold':
      // oxlint-disable-next-line lingui/no-unlocalized-strings -- asset path
      return new URL('../assets/pdf-fonts/noto-sans-arabic/NotoSansArabic-Bold.ttf', import.meta.url)
  }
}

export const loadPdfFonts = createFontLoader({
  expectedLengths: EXPECTED_LENGTHS,
  fetchFont: async (key, signal) => {
    const res = await fetch(fontUrl(key), { signal })
    if (!res.ok) throw new Error(`font ${key}: HTTP ${res.status}`)
    return new Uint8Array(await res.arrayBuffer())
  },
})
