// @vitest-environment jsdom
/**
 * Reflective materials in `ModelViewer` (D4, D8, D18): the `realisticMaterials`
 * option, `setRealisticMaterials(on)` as a live host setting like `setTheme`,
 * the reflection environment the viewer builds and frees, and its strength by
 * theme.
 *
 * What is real: `ModelViewer`, `Chrome`, the environment module. What is
 * faked: the kernel, `SceneRenderer`, WebGL (`WebGLRenderer` and
 * `PMREMGenerator`) and the frame callback.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type * as ThreeTypes from 'three'
import { REFLECTION_STRENGTH } from '../viewport/sceneLook'
import { EMBED_STRINGS, viewerStringsFrom } from './embedStrings'
import { ModelViewer, type ModelViewerOptions } from './ModelViewer'

interface FakeSceneRenderer {
  env: { reflectionEnvironment?: () => ThreeTypes.Texture | null }
  realistic: boolean
  strength: number
  modeCalls: boolean[]
}

const h = vi.hoisted(() => ({
  renderers: [] as unknown[],
  /** One per environment built: how often its target was freed. */
  targets: [] as { disposed: number }[],
  canvases: [] as HTMLCanvasElement[],
  draws: 0,
  frames: [] as FrameRequestCallback[],
  loadKernel: vi.fn(),
}))

const renderers = (): FakeSceneRenderer[] => h.renderers as FakeSceneRenderer[]

vi.mock('three', async (importOriginal) => {
  const actual = await importOriginal<typeof import('three')>()
  class FakeGL {
    domElement = document.createElement('canvas')
    constructor() {
      h.canvases.push(this.domElement)
    }
    setClearColor(): void {}
    setPixelRatio(): void {}
    setSize(): void {}
    render(): void {
      h.draws += 1
    }
    dispose(): void {}
    forceContextLoss(): void {}
    getContext(): { isContextLost(): boolean } {
      return { isContextLost: () => false }
    }
  }
  class FakePMREM {
    fromScene(): { texture: unknown; dispose(): void } {
      const record = { disposed: 0 }
      h.targets.push(record)
      return {
        texture: new actual.Texture(),
        dispose: () => {
          record.disposed += 1
        },
      }
    }
    dispose(): void {}
  }
  return { ...actual, WebGLRenderer: FakeGL, PMREMGenerator: FakePMREM }
})

vi.mock('../viewport/SceneRenderer', async () => {
  const THREE = await import('three')
  class FakeRenderer {
    objectsGroup = new THREE.Group()
    instancesGroup = new THREE.Group()
    sketchGroup = new THREE.Group()
    realistic = false
    strength = 1
    modeCalls: boolean[] = []
    constructor(
      _three: unknown,
      _scene: unknown,
      readonly env: unknown,
    ) {
      this.objectsGroup.add(new THREE.Mesh(new THREE.BoxGeometry(1, 1, 1)))
      h.renderers.push(this)
      // Every other method is a no-op.
      return new Proxy(this, {
        get: (target, prop) => (prop in target ? (target as never)[prop] : () => {}),
      })
    }
    setRealisticMaterials(on: boolean): void {
      this.realistic = on
      this.modeCalls.push(on)
    }
    setReflectionStrength(k: number): void {
      this.strength = k
    }
  }
  return { SceneRenderer: FakeRenderer }
})

vi.mock('./context', async (importOriginal) => ({
  ...(await importOriginal<typeof import('./context')>()),
  computeHidden: () => ({ objectIds: [], instanceIds: [] }),
}))

vi.mock('./loadViewerKernel', () => ({ loadViewerKernel: h.loadKernel }))

const HEW = new Uint8Array([0x50, 0x4b, 0x03, 0x04, 1, 2, 3, 4])

let viewers: ModelViewer[] = []

async function loaded(options: { realisticMaterials: boolean; theme?: 'light' | 'dark' }): Promise<ModelViewer> {
  const viewer = make(options)
  await viewer.load(HEW)
  expect(viewer.state).toEqual({ kind: 'ready' })
  return viewer
}

function make(options: { realisticMaterials: boolean; theme?: 'light' | 'dark' }): ModelViewer {
  const container = document.createElement('div')
  document.body.appendChild(container)
  const viewer = new ModelViewer({
    container,
    strings: viewerStringsFrom(EMBED_STRINGS.en),
    theme: options.theme ?? 'light',
    length: { format: 'm', locale: 'en' },
    realisticMaterials: options.realisticMaterials,
  } as ModelViewerOptions)
  viewers.push(viewer)
  return viewer
}

/** Run every frame asked for, including the ones those ask for. */
function drawPending(): void {
  for (let round = 0; round < 10 && h.frames.length > 0; round++) {
    for (const frame of h.frames.splice(0)) frame(performance.now())
  }
}

beforeEach(() => {
  h.renderers.length = 0
  h.targets.length = 0
  h.canvases.length = 0
  h.frames.length = 0
  h.draws = 0
  h.loadKernel.mockReset()
  h.loadKernel.mockResolvedValue({
    createScene: () => ({
      load: () => {},
      free: () => {},
      set_hidden: () => {},
      camera_state: () => undefined,
    }),
  })
  vi.stubGlobal('requestAnimationFrame', (callback: FrameRequestCallback) => {
    // The loader's own pause must run on; the drawing waits for the test.
    if (/\bnextPaint\b/.test(new Error().stack ?? '')) setTimeout(() => callback(0), 0)
    else h.frames.push(callback)
    return 1
  })
  vi.stubGlobal('cancelAnimationFrame', () => {})
  // jsdom lays nothing out, and a viewer of no size draws nothing.
  vi.spyOn(Element.prototype, 'clientWidth', 'get').mockReturnValue(400)
  vi.spyOn(Element.prototype, 'clientHeight', 'get').mockReturnValue(300)
})

afterEach(() => {
  for (const viewer of viewers) viewer.dispose()
  viewers = []
  document.body.replaceChildren()
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
})

describe('ModelViewer realisticMaterials (D18)', () => {
  it('the option reaches the renderer of the loaded model', async () => {
    await loaded({ realisticMaterials: true })
    expect(renderers()[0].realistic).toBe(true)
  })

  it('setRealisticMaterials changes a shown model and draws it again', async () => {
    const viewer = await loaded({ realisticMaterials: false })
    expect(renderers()[0].realistic).toBe(false)
    drawPending()
    const before = h.draws

    viewer.setRealisticMaterials(true)
    expect(renderers()[0].realistic).toBe(true)
    drawPending()
    expect(h.draws).toBeGreaterThan(before)

    viewer.setRealisticMaterials(false)
    expect(renderers()[0].realistic).toBe(false)
    // Live: the model was not rebuilt.
    expect(renderers()).toHaveLength(1)
  })

  it('a value set before a load, or before the next one, applies to it', async () => {
    const viewer = make({ realisticMaterials: false })
    viewer.setRealisticMaterials(true)
    await viewer.load(HEW)
    expect(renderers()[0].realistic).toBe(true)

    viewer.setRealisticMaterials(false)
    await viewer.load(HEW)
    expect(renderers()).toHaveLength(2)
    expect(renderers()[1].realistic).toBe(false)
  })

  it('after dispose, setRealisticMaterials does nothing', async () => {
    const viewer = await loaded({ realisticMaterials: false })
    viewer.dispose()
    const calls = renderers()[0].modeCalls.length
    expect(() => viewer.setRealisticMaterials(true)).not.toThrow()
    expect(renderers()[0].modeCalls).toHaveLength(calls)
  })
})

describe('ModelViewer reflection environment (D4)', () => {
  it('is built only when the renderer first asks, once per context, and freed by dispose', async () => {
    const viewer = await loaded({ realisticMaterials: true })
    const get = renderers()[0].env.reflectionEnvironment
    expect(get).toBeTypeOf('function')
    expect(h.targets).toHaveLength(0)

    const texture = get?.()
    expect(texture).toBeTruthy()
    expect(get?.()).toBe(texture)
    await viewer.load(HEW)
    expect(renderers()[1].env.reflectionEnvironment?.()).toBe(texture)
    expect(h.targets).toHaveLength(1)
    expect(h.targets[0].disposed).toBe(0)

    viewer.dispose()
    expect(h.targets[0].disposed).toBe(1)
  })

  it('is freed when the context is lost, and a new context builds its own', async () => {
    const viewer = await loaded({ realisticMaterials: true })
    const first = renderers()[0].env.reflectionEnvironment?.()
    expect(first).toBeTruthy()

    h.canvases[0].dispatchEvent(new Event('webglcontextlost'))
    expect(h.targets[0].disposed).toBe(1)

    await viewer.load(HEW)
    const second = renderers()[1].env.reflectionEnvironment?.()
    expect(second).toBeTruthy()
    expect(second).not.toBe(first)
  })
})

describe('ModelViewer reflection strength (D8)', () => {
  it('follows the theme, at load and on setTheme', async () => {
    const viewer = await loaded({ realisticMaterials: true, theme: 'dark' })
    expect(renderers()[0].strength).toBe(REFLECTION_STRENGTH.dark)
    viewer.setTheme('light')
    expect(renderers()[0].strength).toBe(1)
    viewer.setTheme('dark')
    expect(renderers()[0].strength).toBe(REFLECTION_STRENGTH.dark)
  })
})
