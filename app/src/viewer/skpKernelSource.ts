/**
 * The page's one owner of the SketchUp viewer kernel (design D19), part of
 * `hew-viewer.js`. It keeps the compiled `WebAssembly.Module`, a counter of
 * imports and the page's current kernel. The kernel's code is a separate
 * file of the bundle, `hew-viewer-skp.js`, loaded here on first need so a
 * page that never shows a SketchUp file never fetches it.
 *
 * wasm-bindgen's glue binds one instance per module instance. After a trap
 * the next `load()` imports the glue again under a new query (`?r=<n>`),
 * which is a new module instance, and starts it from the kept `Module`: a
 * fresh instance with no second download.
 *
 * Nothing here imports the glue statically: the embed's graph must not reach
 * `wasm/pkg-viewer-skp` (importGraph.test.ts, D13).
 */
import type { SkpKernelSource, SkpViewerKernel } from './ModelViewer'

// The names are not written inside `new URL(...)`: library mode would take a
// literal there for a source file to inline (design D11).
// oxlint-disable-next-line lingui/no-unlocalized-strings -- a file name
const GLUE_FILE = 'hew-viewer-skp.js'
// oxlint-disable-next-line lingui/no-unlocalized-strings -- a file name
const WASM_FILE = 'hew-viewer-skp.wasm'

interface Glue {
  createSkpKernel(module: WebAssembly.Module | URL): Promise<SkpViewerKernel>
}

let module: Promise<WebAssembly.Module> | null = null
let current: Promise<SkpViewerKernel> | null = null
let currentKernel: SkpViewerKernel | null = null
let imports = 0

async function compileWasm(): Promise<WebAssembly.Module> {
  const response = await fetch(new URL(WASM_FILE, import.meta.url))
  if (!response.ok) throw new Error(`HTTP ${response.status}`)
  // One download serves both attempts.
  const spare = response.clone()
  try {
    return await WebAssembly.compileStreaming(response)
  } catch {
    // A server that does not send the wasm MIME type, among others.
    return WebAssembly.compile(await spare.arrayBuffer())
  }
}

async function start(): Promise<SkpViewerKernel> {
  if (module === null) {
    const compiling = compileWasm()
    module = compiling
    compiling.catch(() => {
      if (module === compiling) module = null
    })
  }
  const compiled = await module
  const url = new URL(GLUE_FILE, import.meta.url)
  const n = imports++
  // oxlint-disable-next-line lingui/no-unlocalized-strings -- a query
  if (n > 0) url.search = `?r=${n}`
  const glue = (await import(/* @vite-ignore */ url.href)) as Glue
  const kernel = await glue.createSkpKernel(compiled)
  currentKernel = kernel
  return kernel
}

export const skpKernelSource: SkpKernelSource = {
  load(): Promise<SkpViewerKernel> {
    if (current === null) {
      const started = start()
      current = started
      // A failed load is forgotten, so the next call tries again.
      started.catch(() => {
        if (current === started) current = null
      })
    }
    return current
  },
  discard(kernel: SkpViewerKernel): void {
    if (kernel !== currentKernel) return
    current = null
    currentKernel = null
  },
}
