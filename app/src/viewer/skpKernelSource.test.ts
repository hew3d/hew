// @vitest-environment node
/**
 * SPEC(D19): the page's one owner of the skp kernel. The glue module is a
 * fixture file written beside a copy of the source in a temporary folder, so
 * the real `import()` of a sibling URL, with and without a query suffix, is
 * what runs. Nothing is written into the source tree: other tests read every
 * file there while this one runs. `WebAssembly.compileStreaming`, `compile` and `fetch` are stubbed.
 *
 * Commits to: the export is `skpKernelSource` from './skpKernelSource', and
 * the glue's entry is `createSkpKernel(module)` (D9). The first import has no
 * query; a later one ends in `?r=<n>`.
 */
import { copyFileSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { fileURLToPath, pathToFileURL } from 'node:url'
import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'
import type { SkpKernelSource } from './ModelViewer'

const DIR = mkdtempSync(join(tmpdir(), 'hew-skp-source-'))
const SOURCE = join(DIR, 'skpKernelSource.ts')
const GLUE = join(DIR, 'hew-viewer-skp.js')

const FIXTURE = `
const g = globalThis
g.__skpEvals = g.__skpEvals ?? []
g.__skpEvals.push(import.meta.url)
// Vitest's module runner strips the query from import.meta.url, but the id
// it evaluated the module under still shows in this frame of the stack.
g.__skpIds = g.__skpIds ?? []
g.__skpIds.push((new Error().stack.split('\\n')[1].match(/(hew-viewer-skp\\.js(?:\\?[^:]*)?):\\d+:\\d+/) ?? [])[1])
let made = 0
export async function createSkpKernel(moduleOrUrl) {
  g.__skpCreates = g.__skpCreates ?? []
  g.__skpCreates.push(moduleOrUrl)
  made += 1
  return { createScene() { return {} }, tag: g.__skpEvals.length + ':' + made }
}
`

type Globals = { __skpEvals?: string[]; __skpIds?: (string | undefined)[]; __skpCreates?: unknown[] }
const g = globalThis as unknown as Globals

const MODULE_STREAMED = { kind: 'module-streamed' }
const MODULE_COMPILED = { kind: 'module-compiled' }
const WASM_BYTES = new Uint8Array([0, 0x61, 0x73, 0x6d])

let source: SkpKernelSource
let fetched: string[]
let streaming: ReturnType<typeof vi.fn>
let compile: ReturnType<typeof vi.fn>

beforeAll(() => {
  copyFileSync(fileURLToPath(new URL('skpKernelSource.ts', import.meta.url)), SOURCE)
  writeFileSync(GLUE, FIXTURE)
})
afterAll(() => rmSync(DIR, { recursive: true, force: true }))

beforeEach(async () => {
  g.__skpEvals = []
  g.__skpIds = []
  g.__skpCreates = []
  fetched = []
  vi.stubGlobal(
    'fetch',
    vi.fn(async (input: URL | string) => {
      fetched.push(String(input))
      return new Response(WASM_BYTES)
    }),
  )
  streaming = vi.spyOn(WebAssembly, 'compileStreaming').mockImplementation((async () => MODULE_STREAMED) as never)
  compile = vi.spyOn(WebAssembly, 'compile').mockImplementation((async () => MODULE_COMPILED) as never)
  vi.resetModules()
  const copy = (await import(/* @vite-ignore */ pathToFileURL(SOURCE).href)) as typeof import('./skpKernelSource')
  source = copy.skpKernelSource
})

afterEach(() => {
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
})

describe('SPEC(D19): the skp kernel source', () => {
  it('imports the glue once and compiles the wasm once, for any number of callers', async () => {
    const [a, b] = await Promise.all([source.load(), source.load()])
    const c = await source.load()
    expect(a).toBe(b)
    expect(c).toBe(a)
    expect(g.__skpEvals).toHaveLength(1)
    expect(g.__skpEvals?.[0]).toMatch(/hew-viewer-skp\.js$/)
    expect(g.__skpCreates).toEqual([MODULE_STREAMED])
    expect(streaming).toHaveBeenCalledTimes(1)
    expect(fetched.filter((url) => url.endsWith('hew-viewer-skp.wasm'))).toHaveLength(1)
  })

  it('falls back to compile of the fetched bytes when streaming compilation fails', async () => {
    streaming.mockImplementation(async () => {
      throw new TypeError('bad MIME type')
    })
    await source.load()
    expect(compile).toHaveBeenCalledTimes(1)
    const bytes = compile.mock.calls[0][0] as ArrayBuffer | ArrayBufferView
    const seen = bytes instanceof ArrayBuffer ? new Uint8Array(bytes) : new Uint8Array(bytes.buffer, bytes.byteOffset, bytes.byteLength)
    expect(Array.from(seen)).toEqual(Array.from(WASM_BYTES))
    expect(g.__skpCreates).toEqual([MODULE_COMPILED])
  })

  it('discard of the current kernel makes the next load a fresh instance from the kept Module', async () => {
    const first = await source.load()
    source.discard(first)
    const second = await source.load()
    expect(second).not.toBe(first)
    expect(g.__skpEvals).toHaveLength(2)
    expect(g.__skpIds?.[0]).toBe('hew-viewer-skp.js')
    expect(g.__skpIds?.[1]).toMatch(/^hew-viewer-skp\.js\?r=\d+$/)
    // The same compiled Module, and no second download or compile.
    expect(g.__skpCreates).toEqual([MODULE_STREAMED, MODULE_STREAMED])
    expect(streaming).toHaveBeenCalledTimes(1)
    expect(compile).not.toHaveBeenCalled()
    expect(fetched.filter((url) => url.endsWith('hew-viewer-skp.wasm'))).toHaveLength(1)
    // And it is the current one now.
    expect(await source.load()).toBe(second)
  })

  it('every import after the first has its own counter value', async () => {
    const k1 = await source.load()
    source.discard(k1)
    const k2 = await source.load()
    source.discard(k2)
    await source.load()
    expect(g.__skpEvals).toHaveLength(3)
    expect(g.__skpIds?.[0]).toBe('hew-viewer-skp.js')
    const queries = (g.__skpIds ?? []).slice(1)
    expect(queries).toHaveLength(2)
    expect(queries[0]).not.toBe(queries[1])
    for (const id of queries) expect(id).toMatch(/^hew-viewer-skp\.js\?r=\d+$/)
  })

  it('discard of a kernel that is not current is a no-op', async () => {
    const first = await source.load()
    source.discard(first)
    const second = await source.load()
    source.discard(first)
    expect(await source.load()).toBe(second)
    expect(g.__skpEvals).toHaveLength(2)
    // A kernel the source never made.
    source.discard({ createScene: () => ({}) as never })
    expect(await source.load()).toBe(second)
  })

  it('a load that failed is forgotten, so the next call tries again', async () => {
    streaming.mockImplementation(async () => {
      throw new TypeError('bad MIME type')
    })
    compile.mockImplementationOnce(async () => {
      throw new WebAssembly.CompileError('nope')
    })
    await expect(source.load()).rejects.toBeTruthy()
    const kernel = await source.load()
    expect(kernel).toBeTruthy()
    expect(g.__skpCreates).toEqual([MODULE_COMPILED])
  })
})
