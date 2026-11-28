/**
 * Loads the model viewer's kernel (crates/wasm-viewer), the small read-only
 * module every viewer runs, in the Library as in the embed. It is not the
 * app's kernel: nothing here records input, installs failure handlers or
 * registers a scene, so a viewer cannot reach the open document
 * (docs/design/model-viewer.md D12, D18). The embed bundle includes this
 * file, so it imports only the generated module.
 */
import init, { Scene } from '../wasm/pkg-viewer/wasm_viewer.js'

export interface ViewerKernel {
  /** A new, empty scene. The caller frees it. */
  createScene(): Scene
}

export type { Scene as ViewerScene } from '../wasm/pkg-viewer/wasm_viewer.js'

// One initialization for the page, shared by every viewer on it.
let kernelPromise: Promise<ViewerKernel> | null = null

/**
 * Fetches and starts the viewer kernel, once for the page.
 *
 * `wasmUrl` says where the module is when the script that asks for it is not
 * bundled with it; left out, the generated module's own default is used. The
 * call that starts the load decides it, and later calls share that load.
 *
 * A failed load is forgotten, so the next call tries again.
 */
export function loadViewerKernel(wasmUrl?: URL | string): Promise<ViewerKernel> {
  if (kernelPromise === null) {
    const started = wasmUrl === undefined ? init() : init({ module_or_path: wasmUrl })
    kernelPromise = started.then(
      (): ViewerKernel => ({ createScene: () => new Scene() }),
      (error: unknown) => {
        kernelPromise = null
        throw error
      },
    )
  }
  return kernelPromise
}
