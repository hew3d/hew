/**
 * Entry of `hew-viewer-skp.js` (design D9): the `skp` build's generated glue
 * and one function over it. The embed loads this file as a sibling of its own
 * script and calls `createSkpKernel` with the compiled module, or with its
 * address when it could not compile one itself. Nothing else of the viewer is
 * in this file's graph (D10, D13); a type-only import is fine.
 */
import init, { Scene } from '../wasm/pkg-viewer-skp/wasm_viewer.js'
import type { SkpViewerKernel, SkpViewerScene } from './ModelViewer'

/**
 * Starts the SketchUp-capable viewer kernel from `module` and returns it. Each
 * call starts the module again: a glue module that is evaluated afresh keeps
 * its own instance, which is how the embed replaces a kernel that trapped
 * (D19).
 */
export async function createSkpKernel(module: WebAssembly.Module | URL): Promise<SkpViewerKernel> {
  await init({ module_or_path: module })
  return { createScene: () => new Scene() as unknown as SkpViewerScene }
}
