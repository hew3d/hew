/**
 * The GPU classification shared with the model viewer: what a throwaway
 * probe context saw, and whether that means a software rasterizer. The
 * standalone viewer embed reaches this module, so it imports nothing (no
 * lingui, platform or `io/fileHost`). The app's side of GPU triage, with the
 * debug override and the failure copy, is `gpuCapability.ts`.
 */

/** What the throwaway probe context observed. */
export interface GpuProbeResult {
  /**
   * Whether a WebGL2 context with `failIfMajorPerformanceCaveat: true`
   * could be created. `false` on software rasterizers — and in environments
   * with no GL at all, which is why the caller must only interpret this
   * after the REAL context has been created successfully.
   */
  caveatContextOk: boolean
  /** Unmasked renderer string, or `''` when unavailable or blocked. */
  rendererString: string
}

/**
 * Known software-rasterizer names. Absence proves nothing (WebKitGTK masks
 * the string as "Apple GPU"), which is why the caveat probe is the primary
 * signal and this only corroborates.
 */
const SOFTWARE_RENDERER = /swiftshader|llvmpipe|softpipe|swrast|software rasterizer|microsoft basic render/i

/**
 * Decide "running on a software rasterizer" from probe results. Pure.
 *
 * Contract: call this only after the real (no-caveat) WebGL2 context was
 * created successfully — on that premise, a refused caveat context means
 * the context the browser DID hand out carries a major performance caveat,
 * i.e. software rendering. A hardware context passes the caveat probe and
 * carries no software renderer name, so this never returns true on real GL.
 */
export function isSoftwareRenderer(probe: GpuProbeResult): boolean {
  if (!probe.caveatContextOk) return true
  return SOFTWARE_RENDERER.test(probe.rendererString)
}

/**
 * Create the throwaway caveat-probe context and read the renderer string.
 * Never throws; the probe context is released via `WEBGL_lose_context` and
 * its canvas never enters the DOM, so the real renderer is undisturbed.
 * In DOM-less environments (unit tests) this reports a failed probe, which
 * is harmless: there the real context fails too, taking the failure path.
 */
export function probeGpuAcceleration(): GpuProbeResult {
  let caveatContextOk = false
  let rendererString = ''
  try {
    const canvas = document.createElement('canvas')
    canvas.width = 1
    canvas.height = 1
    const gl = canvas.getContext('webgl2', { failIfMajorPerformanceCaveat: true })
    if (gl !== null) {
      caveatContextOk = true
      try {
        const ext = gl.getExtension('WEBGL_debug_renderer_info')
        if (ext !== null) {
          const renderer: unknown = gl.getParameter(ext.UNMASKED_RENDERER_WEBGL)
          if (typeof renderer === 'string') rendererString = renderer
        }
      } catch {
        /* renderer string stays '' — the caveat result alone still decides */
      }
      gl.getExtension('WEBGL_lose_context')?.loseContext()
    }
  } catch {
    /* no DOM / hostile getContext — report a failed probe */
  }
  return { caveatContextOk, rendererString }
}
