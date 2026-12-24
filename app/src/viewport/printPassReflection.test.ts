// @vitest-environment jsdom
/**
 * Reflection strength in a print pass (reflective materials, D8): a print
 * draws at strength 1 whatever the app's theme, and puts the live value back
 * at the end. The live value travels in `PrintPassHandles`, beside `lightRig`.
 *
 * The WebGL renderer and `SceneRenderer` are fakes; `renderPrintPages` is real.
 */
import * as THREE from 'three'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { afterPrintPasses, renderPrintPages, type PrintPageRequest, type PrintPassHandles } from './printPass'

beforeEach(() => {
  vi.stubGlobal(
    'ImageData',
    class {
      constructor(
        readonly data: Uint8ClampedArray,
        readonly width: number,
        readonly height: number,
      ) {}
    },
  )
  vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue({ putImageData: () => {} } as never)
  vi.spyOn(HTMLCanvasElement.prototype, 'toBlob').mockImplementation((done) => done(new Blob(['page'])))
})

afterEach(() => {
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
})

/** `live` is the strength the on-screen view is showing. */
function setup(live: number, opts: { failAt?: number } = {}) {
  let strength = live
  const drawnAt: number[] = []
  const litAt: number[][] = []
  const ambient = new THREE.AmbientLight(0xffffff, 0.72)
  const dirLight = new THREE.DirectionalLight(0xffffff, 0.55)
  let renders = 0
  const sceneRenderer = {
    annotationsGroup: new THREE.Group(),
    beginPrintPass: () => {},
    endPrintPass: () => {},
    setSectionPlane: () => {},
    collectPrintEdgeSegments: () => new Float32Array(),
    getRenderMode: () => 'shaded',
    updateAnnotationBillboards: () => {},
    setReflectionStrength: (k: number) => {
      strength = k
    },
  }
  const renderer = {
    getContext: () => ({ MAX_RENDERBUFFER_SIZE: 1, getParameter: () => 4096, isContextLost: () => false }),
    getClearColor: (target: THREE.Color) => target,
    getClearAlpha: () => 1,
    setClearColor: () => {},
    getRenderTarget: () => null,
    setRenderTarget: () => {},
    getViewport: (target: THREE.Vector4) => target,
    setViewport: () => {},
    render: () => {
      drawnAt.push(strength)
      litAt.push([ambient.intensity, dirLight.intensity])
      if (renders++ === opts.failAt) throw new Error('draw failed')
    },
    readRenderTargetPixels: () => {},
  }
  const handles = {
    renderer: renderer as unknown as THREE.WebGLRenderer,
    scene: new THREE.Scene(),
    rig: { active: new THREE.PerspectiveCamera() } as unknown as PrintPassHandles['rig'],
    sceneRenderer: sceneRenderer as unknown as PrintPassHandles['sceneRenderer'],
    ambient,
    dirLight,
    lightRig: { ambient: 2, directional: 1.7 },
    reflectionStrength: live,
    gridAxes: [],
    hideAlways: [],
    viewportCssSize: () => ({ width: 100, height: 100 }),
    liveTheme: () => 'dark' as const,
    liveSection: () => null,
  }
  /** What the Viewport's theme subscription writes to the live view. */
  const applyDarkTheme = (): void => {
    strength = 0.52
    ambient.intensity = 0.4
    dirLight.intensity = 0.9
    handles.reflectionStrength = 0.52
  }
  const live3 = (): number[] => [strength, ambient.intensity, dirLight.intensity]
  return { handles, drawnAt, litAt, applyDarkTheme, live: live3, strength: () => strength }
}

const PAGE: PrintPageRequest = { widthPx: 4, heightPx: 4, camera: { kind: 'live' } } as PrintPageRequest
const OPTS = {
  style: 'shaded',
  dpi: 96,
  format: 'image/png',
  includeGridAxes: false,
  includeAnnotations: true,
  includeGuides: false,
  restrictTo: null,
} as unknown as Parameters<typeof renderPrintPages>[2]

describe('print pass reflection strength (D8)', () => {
  it.each([0.52, 0.3])('draws every page at 1 and restores the live %f', async (live) => {
    const h = setup(live)
    const blobs = await renderPrintPages(h.handles, [PAGE, PAGE], OPTS)
    expect(blobs).toHaveLength(2)
    expect(h.drawnAt).toEqual([1, 1])
    expect(h.strength()).toBe(live)
  })

  it('restores the live value when a page fails to draw', async () => {
    const h = setup(0.52, { failAt: 1 })
    await expect(renderPrintPages(h.handles, [PAGE, PAGE], OPTS)).rejects.toThrow('draw failed')
    expect(h.drawnAt).toEqual([1, 1])
    expect(h.strength()).toBe(0.52)
  })
})

describe('a theme change during a print pass (D8)', () => {
  it('leaves the remaining pages alone and applies once the pass is over', async () => {
    const h = setup(1)
    await renderPrintPages(h.handles, [PAGE, PAGE, PAGE], OPTS, (done) => {
      if (done === 1) afterPrintPasses(h.applyDarkTheme)
    })
    await Promise.resolve()
    expect(h.drawnAt).toEqual([1, 1, 1])
    expect(h.litAt).toEqual([[2, 1.7], [2, 1.7], [2, 1.7]])
    expect(h.live()).toEqual([0.52, 0.4, 0.9])
  })

  it('waits for a queued pass too, and applies after a failed one', async () => {
    const h = setup(1, { failAt: 1 })
    const first = renderPrintPages(h.handles, [PAGE], OPTS)
    const second = renderPrintPages(h.handles, [PAGE], OPTS)
    afterPrintPasses(h.applyDarkTheme)
    await first
    await expect(second).rejects.toThrow('draw failed')
    await Promise.resolve()
    expect(h.drawnAt).toEqual([1, 1])
    expect(h.live()).toEqual([0.52, 0.4, 0.9])
  })

  it('applies at once when no pass is running', async () => {
    const h = setup(1)
    await renderPrintPages(h.handles, [PAGE], OPTS)
    afterPrintPasses(h.applyDarkTheme)
    expect(h.live()).toEqual([0.52, 0.4, 0.9])
  })
})
