// @vitest-environment jsdom
/**
 * SPEC(D17 to D24): a SketchUp file in `ModelViewer`, with mocked kernels.
 * (design: skpwright-site-support.md). Written before the implementation.
 *
 * What is real: `ModelViewer`, `Chrome`, the state machine. What is faked: the
 * two kernels, WebGL (`three`'s `WebGLRenderer`), `SceneRenderer`, the clock
 * and the frame callback. A fake skp scene answers `load_skp_begin` and
 * `load_skp_step` from a script and logs every call, so the order of D21 is a
 * log comparison.
 *
 * Reading of the doc these tests commit to:
 * - the clock behind "50 ms" is `performance.now()`;
 * - a pause in the stepped loop is one `requestAnimationFrame` (`nextPaint`);
 * - the sniff is `sniffFormat(bytes): 'hew' | 'skp' | 'unknown'` in inspect.ts;
 * - a "progress" is a `loading` state that carries `progress`.
 */
import { readFileSync } from 'node:fs'
import { join } from 'node:path'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { EMBED_STRINGS, viewerStringsFrom } from './embedStrings'
import { sniffFormat } from './inspect'
import {
  ModelViewer,
  type SkpKernelSource,
  type SkpViewerKernel,
  type SkpViewerScene,
  type ViewerLoadResult,
  type ViewerState,
  type ViewerStrings,
} from './ModelViewer'

// --------------------------------------------------------------------- mocks

const h = vi.hoisted(() => {
  const log: string[] = []
  const state = {
    glFails: false,
    clock: 0,
    paints: 0,
    /** Called as the n-th frame callback fires (counted from `reset`). */
    onPaint: null as null | ((n: number) => void),
  }
  /** Scenes the fake `SceneRenderer` was made for. */
  const shown: unknown[] = []
  return { log, state, shown }
})

vi.mock('three', async (importOriginal) => {
  const actual = await importOriginal<typeof import('three')>()
  class FakeGL {
    domElement = document.createElement('canvas')
    constructor() {
      if (h.state.glFails) throw new Error('no WebGL')
      h.log.push('gl')
    }
    setClearColor(): void {}
    setPixelRatio(): void {}
    setSize(): void {}
    render(): void {}
    dispose(): void {}
    forceContextLoss(): void {}
    getContext(): { isContextLost(): boolean } {
      return { isContextLost: () => false }
    }
  }
  return { ...actual, WebGLRenderer: FakeGL }
})

vi.mock('../viewport/SceneRenderer', async () => {
  const THREE = await import('three')
  class FakeRenderer {
    objectsGroup = new THREE.Group()
    instancesGroup = new THREE.Group()
    sketchGroup = new THREE.Group()
    constructor(_three: unknown, scene: { isEmpty?: boolean }) {
      h.shown.push(scene)
      if (scene.isEmpty !== true) this.objectsGroup.add(new THREE.Mesh(new THREE.BoxGeometry(1, 1, 1)))
      // Every other method is a no-op.
      return new Proxy(this, {
        get: (target, prop) => (prop in target ? (target as never)[prop] : () => {}),
      })
    }
  }
  return { SceneRenderer: FakeRenderer }
})

vi.mock('./context', async (importOriginal) => ({
  ...(await importOriginal<typeof import('./context')>()),
  computeHidden: () => ({ objectIds: [], instanceIds: [] }),
}))

const plain = vi.hoisted(() => ({
  loadKernel: vi.fn(),
}))
vi.mock('./loadViewerKernel', () => ({ loadViewerKernel: plain.loadKernel }))

// --------------------------------------------------------------------- fakes

type Progress = {
  phase: 'idle' | 'shapes' | 'objects' | 'finishing' | 'done' | 'failed'
  done: number
  total: number
  reason?: 'not-skp' | 'version' | 'damaged' | 'empty' | 'too-large'
  version?: string
}

interface Script {
  begin: Progress
  steps: Progress[]
  /** Clock ms one `load_skp_step` takes. Default 0. */
  stepMs?: number
  /** The done scene has nothing visible. */
  isEmpty?: boolean
  /** Thrown instead of answering, by call: `begin`, or the step's index. */
  throwAt?: { begin?: unknown; step?: Record<number, unknown> }
}

const HAPPY: Script = {
  begin: { phase: 'shapes', done: 0, total: 2 },
  steps: [
    { phase: 'shapes', done: 1, total: 2 },
    { phase: 'objects', done: 0, total: 1 },
    { phase: 'objects', done: 1, total: 1 },
    { phase: 'finishing', done: 0, total: 1 },
    { phase: 'done', done: 1, total: 1, version: 'SketchUp 2019' },
  ],
}

const failing = (reason: NonNullable<Progress['reason']>): Script => ({
  begin: { phase: 'shapes', done: 0, total: 1 },
  steps: [{ phase: 'failed', done: 0, total: 0, reason }],
})

let sceneIds = 0

class FakeSkpScene {
  readonly id = `skp${++sceneIds}`
  readonly isEmpty: boolean
  stepIndex = 0
  freed = false
  constructor(readonly script: Script) {
    this.isEmpty = script.isEmpty === true
  }
  load_skp_begin(_bytes: Uint8Array): string {
    h.log.push('begin')
    if (this.script.throwAt?.begin !== undefined) throw this.script.throwAt.begin
    return JSON.stringify(this.script.begin)
  }
  load_skp_step(): string {
    h.log.push('step')
    const index = this.stepIndex++
    h.state.clock += this.script.stepMs ?? 0
    const thrown = this.script.throwAt?.step?.[index]
    if (thrown !== undefined) throw thrown
    return JSON.stringify(this.script.steps[Math.min(index, this.script.steps.length - 1)])
  }
  load_skp_cancel(): void {
    h.log.push('cancel')
  }
  free(): void {
    h.log.push(`free:${this.id}`)
    this.freed = true
  }
  set_hidden(): void {}
  camera_state(): undefined {
    return undefined
  }
}

class FakePlainScene {
  readonly id = `plain${++sceneIds}`
  isEmpty = false
  loaded: Uint8Array | null = null
  freed = false
  load(bytes: Uint8Array): void {
    this.loaded = bytes
  }
  free(): void {
    h.log.push(`free:${this.id}`)
    this.freed = true
  }
  set_hidden(): void {}
  camera_state(): undefined {
    return undefined
  }
}

function skpKernel(scripts: Script[] | (() => unknown)): SkpViewerKernel & { scenes: FakeSkpScene[] } {
  const queue = Array.isArray(scripts) ? [...scripts] : null
  const scenes: FakeSkpScene[] = []
  return {
    scenes,
    createScene: () => {
      h.log.push('createScene')
      if (queue === null) (scripts as () => unknown)()
      const scene = new FakeSkpScene(queue?.shift() ?? HAPPY)
      scenes.push(scene)
      return scene as unknown as SkpViewerScene
    },
  }
}

interface FakeSource extends SkpKernelSource {
  load: ReturnType<typeof vi.fn<() => Promise<SkpViewerKernel>>>
  discard: ReturnType<typeof vi.fn<(kernel: SkpViewerKernel) => void>>
}

function source(...kernels: SkpViewerKernel[]): FakeSource {
  let next = 0
  return {
    load: vi.fn(async () => {
      h.log.push('kernel')
      return kernels[Math.min(next++, kernels.length - 1)]
    }),
    discard: vi.fn(() => {
      h.log.push('discard')
    }),
  }
}

function plainKernel(): { createScene: ReturnType<typeof vi.fn>; scenes: FakePlainScene[] } {
  const scenes: FakePlainScene[] = []
  return {
    scenes,
    createScene: vi.fn(() => {
      h.log.push('createPlain')
      const scene = new FakePlainScene()
      scenes.push(scene)
      return scene
    }),
  }
}

// ------------------------------------------------------------------- helpers

const SKP = new Uint8Array([0xff, 0xfe, 0xff, 0x0e, 1, 2, 3, 4])
const HEW = new Uint8Array([0x50, 0x4b, 0x03, 0x04, 1, 2, 3, 4])

const STRINGS: ViewerStrings = {
  ...viewerStringsFrom(EMBED_STRINGS.en),
  errorSkpUnsupported: 'SKP-UNSUPPORTED-TEXT',
} as ViewerStrings

type Extended = ModelViewer & { format?: 'hew' | 'skp'; sketchupVersion?: string }

interface Seen {
  state: ViewerState
  format: string | undefined
  version: string | undefined
}

interface Made {
  viewer: Extended
  seen: Seen[]
}

let viewers: ModelViewer[] = []

function makeViewer(skp?: SkpKernelSource, strings: ViewerStrings = STRINGS): Made {
  const container = document.createElement('div')
  document.body.appendChild(container)
  const seen: Seen[] = []
  const viewer: Extended = new ModelViewer({
    container,
    strings,
    theme: 'light',
    length: { format: 'm', locale: 'en' },
    skpKernel: skp,
    onStateChange: (state) => {
      const progress = state.kind === 'loading' && state.progress !== undefined
      h.log.push(progress ? 'progress' : `state:${state.kind}${state.kind === 'error' ? `:${state.error}` : ''}`)
      seen.push({ state, format: viewer.format, version: viewer.sketchupVersion })
    },
  })
  viewers.push(viewer)
  h.log.length = 0
  h.state.paints = 0
  return { viewer, seen }
}

/** `load` as the new API types it; the stub still says `void`. */
function load(viewer: ModelViewer, bytes: Uint8Array): Promise<ViewerLoadResult> {
  return viewer.load(bytes) as unknown as Promise<ViewerLoadResult>
}

const order = (): string[] => h.log.filter((entry) => entry !== 'progress' && entry !== 'frame')
const count = (entry: string): number => h.log.filter((e) => e === entry).length

function progressValues(seen: Seen[]): number[] {
  return seen.flatMap((s) => (s.state.kind === 'loading' && s.state.progress !== undefined ? [s.state.progress] : []))
}

beforeEach(() => {
  h.log.length = 0
  h.shown.length = 0
  h.state.glFails = false
  h.state.clock = 0
  h.state.paints = 0
  h.state.onPaint = null
  plain.loadKernel.mockReset()
  vi.spyOn(performance, 'now').mockImplementation(() => h.state.clock)
  vi.stubGlobal('requestAnimationFrame', (callback: FrameRequestCallback) => {
    // A pause of the loader is `nextPaint`. Any other frame request is the
    // renderer's own scheduler drawing a shown model (show -> openingView ->
    // OrbitControls 'change'), which a .hew load makes too; it is not a pause.
    const pause = /\bnextPaint\b/.test(new Error().stack ?? '')
    if (!pause) {
      h.log.push('frame')
      setTimeout(() => callback(0), 0)
      return 0
    }
    h.state.paints += 1
    const n = h.state.paints
    h.log.push('paint')
    setTimeout(() => {
      h.state.onPaint?.(n)
      callback(0)
    }, 0)
    return n
  })
  vi.stubGlobal('cancelAnimationFrame', () => {})
  vi.spyOn(console, 'warn').mockImplementation(() => {})
})

afterEach(() => {
  for (const viewer of viewers) viewer.dispose()
  viewers = []
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
})

// ------------------------------------------------------------------ the sniff

describe('SPEC(D17): the first four bytes say what a file is', () => {
  it('50 4B 03 04 is a .hew, FF FE FF 0E is a .skp', () => {
    expect(sniffFormat(HEW)).toBe('hew')
    expect(sniffFormat(SKP)).toBe('skp')
    expect(sniffFormat(new Uint8Array([0x50, 0x4b, 0x03, 0x04]))).toBe('hew')
    expect(sniffFormat(new Uint8Array([0xff, 0xfe, 0xff, 0x0e]))).toBe('skp')
  })

  it.each([
    ['empty', []],
    ['three bytes of a .hew prefix', [0x50, 0x4b, 0x03]],
    ['three bytes of a .skp prefix', [0xff, 0xfe, 0xff]],
    ['zeros', [0, 0, 0, 0]],
    ['a zip with an empty archive marker', [0x50, 0x4b, 0x05, 0x06]],
    ['a .skp prefix that differs in the last byte', [0xff, 0xfe, 0xff, 0x0d]],
    ['plain text', [0x68, 0x65, 0x77, 0x21]],
  ])('%s is unknown', (_, bytes) => {
    expect(sniffFormat(new Uint8Array(bytes))).toBe('unknown')
  })

  it('reads the view, not the buffer under it', () => {
    const buffer = new Uint8Array([9, 9, 0xff, 0xfe, 0xff, 0x0e, 7]).buffer
    expect(sniffFormat(new Uint8Array(buffer, 2, 4))).toBe('skp')
    expect(sniffFormat(new Uint8Array(buffer, 0, 4))).toBe('unknown')
  })

  it('unknown bytes show not-hew and fetch no kernel of either kind', async () => {
    const skpSource = source(skpKernel([HAPPY]))
    for (const bytes of [[], [0x50, 0x4b, 0x03], [0, 0, 0, 0], [0xff, 0xfe, 0xff, 0x0d]]) {
      const { viewer } = makeViewer(skpSource)
      const result = await load(viewer, new Uint8Array(bytes))
      expect(result).toEqual({ state: 'error', error: 'not-hew' })
      expect(viewer.state).toEqual({ kind: 'error', error: 'not-hew' })
    }
    expect(plain.loadKernel).not.toHaveBeenCalled()
    expect(skpSource.load).not.toHaveBeenCalled()
  })

  it('SketchUp bytes with no skpKernel option show not-hew, and fetch no kernel', async () => {
    const { viewer } = makeViewer(undefined)
    const result = await load(viewer, SKP)
    expect(result).toEqual({ state: 'error', error: 'not-hew' })
    expect(plain.loadKernel).not.toHaveBeenCalled()
  })

  it('the Library viewer passes no skpKernel, so SketchUp bytes show not-hew there', () => {
    const text = readFileSync(join(process.cwd(), 'src/viewer/LibraryViewer.tsx'), 'utf8')
    expect(text).not.toMatch(/skpKernel/i)
  })
})

// ------------------------------------------------------- a .hew, as before

describe('SPEC(D18): ModelViewer.load returns the result', () => {
  it('a .hew resolves ready with format hew, on the plain kernel only', async () => {
    const kernel = plainKernel()
    plain.loadKernel.mockResolvedValue(kernel)
    const skpSource = source(skpKernel([HAPPY]))
    const { viewer, seen } = makeViewer(skpSource)
    const result = await load(viewer, HEW)
    // The harness itself: the plain path reaches ready on the fakes.
    expect(viewer.state).toEqual({ kind: 'ready' })
    expect(result).toEqual({ state: 'ready', format: 'hew' })
    expect(result.sketchupVersion).toBeUndefined()
    expect(kernel.scenes[0].loaded).toBe(HEW)
    expect(skpSource.load).not.toHaveBeenCalled()
    // The fields are set before the state turns ready.
    expect(seen[seen.length - 1]).toMatchObject({ state: { kind: 'ready' }, format: 'hew' })
    expect(viewer.format).toBe('hew')
    expect(viewer.sketchupVersion).toBeUndefined()
  })

  it('a damaged .hew resolves error, and a plain-kernel trap does not discard the skp kernel', async () => {
    const kernel = plainKernel()
    kernel.createScene.mockImplementation(() => {
      throw new WebAssembly.RuntimeError('unreachable')
    })
    plain.loadKernel.mockResolvedValue(kernel)
    const skpSource = source(skpKernel([HAPPY]))
    const { viewer } = makeViewer(skpSource)
    const result = await load(viewer, HEW)
    expect(result.state).toBe('error')
    expect(skpSource.discard).not.toHaveBeenCalled()
  })

  it('a load after dispose resolves superseded', async () => {
    const { viewer } = makeViewer(source(skpKernel([HAPPY])))
    viewer.dispose()
    expect((await load(viewer, SKP)).state).toBe('superseded')
  })
})

// ------------------------------------------------------- the order of a load

describe('SPEC(D21): the order inside a SketchUp load', () => {
  it('loading, WebGL, kernel, scene, one paint, begin, the steps, ready', async () => {
    const { viewer } = makeViewer(source(skpKernel([HAPPY])))
    const result = await load(viewer, SKP)
    expect(result).toEqual({ state: 'ready', format: 'skp', sketchupVersion: 'SketchUp 2019' })
    expect(order()).toEqual([
      'state:loading',
      'gl',
      'kernel',
      'createScene',
      'paint',
      'begin',
      'step',
      'step',
      'step',
      'step',
      'step',
      'state:ready',
    ])
  })

  it('a WebGL failure shows webgl without fetching the skp kernel', async () => {
    h.state.glFails = true
    const skpSource = source(skpKernel([HAPPY]))
    const { viewer } = makeViewer(skpSource)
    const result = await load(viewer, SKP)
    expect(result).toEqual({ state: 'error', error: 'webgl' })
    expect(skpSource.load).not.toHaveBeenCalled()
    expect(plain.loadKernel).not.toHaveBeenCalled()
  })

  it('a skp kernel that does not load shows fetch, and the next load asks the source again', async () => {
    const skpSource = source(skpKernel([HAPPY]))
    skpSource.load.mockRejectedValueOnce(new Error('network'))
    const { viewer } = makeViewer(skpSource)
    expect(await load(viewer, SKP)).toEqual({ state: 'error', error: 'fetch' })
    expect(await load(viewer, SKP)).toMatchObject({ state: 'ready', format: 'skp' })
    expect(skpSource.load).toHaveBeenCalledTimes(2)
  })

  it('yields once 50 ms of steps have passed, and not before', async () => {
    // 20 ms a step: the third step crosses 50 ms; the next two total 40.
    const { viewer } = makeViewer(source(skpKernel([{ ...HAPPY, stepMs: 20 }])))
    await load(viewer, SKP)
    expect(order().slice(order().indexOf('begin'))).toEqual([
      'begin',
      'step',
      'step',
      'step',
      'paint',
      'step',
      'step',
      'state:ready',
    ])
  })

  it('does not yield for a batch that stays under 50 ms', async () => {
    const { viewer } = makeViewer(source(skpKernel([{ ...HAPPY, stepMs: 9 }])))
    await load(viewer, SKP)
    expect(count('paint')).toBe(1)
  })

  it('the pending scene replaces the shown model on done, and is not freed', async () => {
    const kernel = skpKernel([HAPPY])
    const { viewer } = makeViewer(source(kernel))
    await load(viewer, SKP)
    expect(h.shown).toEqual([kernel.scenes[0]])
    expect(kernel.scenes[0].freed).toBe(false)
  })

  it('a second load replaces the first model and frees it once', async () => {
    const kernel = skpKernel([HAPPY, HAPPY])
    const { viewer } = makeViewer(source(kernel))
    await load(viewer, SKP)
    await load(viewer, SKP)
    expect(count(`free:${kernel.scenes[0].id}`)).toBe(1)
    expect(kernel.scenes[1].freed).toBe(false)
  })

  it('a .skp never touches the plain kernel, and a .hew never touches the skp kernel', async () => {
    const plainK = plainKernel()
    plain.loadKernel.mockResolvedValue(plainK)
    const skpK = skpKernel([HAPPY])
    const skpSource = source(skpK)
    const { viewer } = makeViewer(skpSource)
    await load(viewer, SKP)
    expect(plain.loadKernel).not.toHaveBeenCalled()
    await load(viewer, HEW)
    expect(plainK.scenes).toHaveLength(1)
    expect(skpK.scenes).toHaveLength(1)
    expect(skpSource.load).toHaveBeenCalledTimes(1)
  })

  it('SPEC(D20): the scene that is loaded is only ever called through the kernel that made it', async () => {
    const first = skpKernel([HAPPY])
    const second = skpKernel([HAPPY])
    const skpSource = source(first, second)
    const { viewer } = makeViewer(skpSource)
    await load(viewer, SKP)
    // The page discarded `first`; the next load is on `second`, and `first`'s
    // scene is not handed to it.
    await load(viewer, SKP)
    expect(first.scenes).toHaveLength(1)
    expect(second.scenes).toHaveLength(1)
    expect(h.shown[1]).toBe(second.scenes[0])
  })
})

// ------------------------------------------------------------------- results

describe('SPEC(D18): format and sketchupVersion', () => {
  it('are set before ready, absent while loading, and cleared when a load starts', async () => {
    const plainK = plainKernel()
    plain.loadKernel.mockResolvedValue(plainK)
    const { viewer, seen } = makeViewer(source(skpKernel([HAPPY])))
    await load(viewer, SKP)
    expect(viewer.format).toBe('skp')
    expect(viewer.sketchupVersion).toBe('SketchUp 2019')
    const ready = seen.find((s) => s.state.kind === 'ready')
    expect(ready).toMatchObject({ format: 'skp', version: 'SketchUp 2019' })
    seen.length = 0
    await load(viewer, HEW)
    expect(seen[0].state.kind).toBe('loading')
    expect(seen[0].format).toBeUndefined()
    expect(seen[0].version).toBeUndefined()
    expect(viewer.format).toBe('hew')
    expect(viewer.sketchupVersion).toBeUndefined()
  })

  it('a done import with no version leaves sketchupVersion absent', async () => {
    const script: Script = { ...HAPPY, steps: [...HAPPY.steps.slice(0, -1), { phase: 'done', done: 1, total: 1 }] }
    const { viewer } = makeViewer(source(skpKernel([script])))
    const result = await load(viewer, SKP)
    expect(result.state).toBe('ready')
    expect(result.format).toBe('skp')
    expect(result.sketchupVersion).toBeUndefined()
  })

  it('a done import with nothing visible is empty, with its format and version', async () => {
    const { viewer, seen } = makeViewer(source(skpKernel([{ ...HAPPY, isEmpty: true }])))
    const result = await load(viewer, SKP)
    expect(result).toEqual({ state: 'empty', format: 'skp', sketchupVersion: 'SketchUp 2019' })
    expect(seen[seen.length - 1]).toMatchObject({ state: { kind: 'empty' }, format: 'skp', version: 'SketchUp 2019' })
  })
})

describe('SPEC(D23): progress', () => {
  it('each batch sets a progress in [0, 0.95] that never goes back', async () => {
    // 60 ms a step: every step ends a batch.
    const { viewer, seen } = makeViewer(source(skpKernel([{ ...HAPPY, stepMs: 60 }])))
    await load(viewer, SKP)
    const values = progressValues(seen)
    expect(values.length).toBeGreaterThanOrEqual(3)
    for (const value of values) {
      expect(value).toBeGreaterThanOrEqual(0)
      expect(value).toBeLessThanOrEqual(0.95 + 1e-9)
    }
    expect([...values].sort((a, b) => a - b)).toEqual(values)
    // shapes 1 of 2: 0.5 of 0.5; objects 0 of 1: 0.5; finishing holds 0.95.
    const near = (want: number): boolean => values.some((v) => Math.abs(v - want) < 1e-6)
    expect(near(0.25)).toBe(true)
    expect(near(0.5)).toBe(true)
    expect(near(0.95)).toBe(true)
  })

  it('a phase with no items counts as 0', async () => {
    const script: Script = {
      begin: { phase: 'shapes', done: 0, total: 0 },
      steps: [
        { phase: 'shapes', done: 0, total: 0 },
        { phase: 'done', done: 1, total: 1 },
      ],
      stepMs: 60,
    }
    const { viewer, seen } = makeViewer(source(skpKernel([script])))
    await load(viewer, SKP)
    const values = progressValues(seen)
    expect(values.length).toBeGreaterThanOrEqual(1)
    for (const value of values) expect(value).toBe(0)
  })

  it('a load that stays inside one batch reports no progress', async () => {
    const { viewer, seen } = makeViewer(source(skpKernel([HAPPY])))
    await load(viewer, SKP)
    expect(progressValues(seen)).toEqual([])
  })
})

// -------------------------------------------------------------------- errors

describe('SPEC(D24): what a failed import shows', () => {
  it.each([
    ['not-skp', 'error', 'not-hew'],
    ['version', 'error', 'skp-unsupported'],
    ['damaged', 'error', 'damaged'],
    ['too-large', 'error', 'too-large'],
  ] as const)('reason %s is %s %s', async (reason, state, error) => {
    const kernel = skpKernel([failing(reason)])
    const { viewer } = makeViewer(source(kernel))
    const result = await load(viewer, SKP)
    expect(result).toMatchObject({ state, error })
    expect(viewer.element.getAttribute('data-error')).toBe(error)
    // A failed answer cancels and frees the pending scene.
    expect(h.log).toContain('cancel')
    expect(h.log).toContain(`free:${kernel.scenes[0].id}`)
  })

  it('reason empty is the empty state', async () => {
    const { viewer } = makeViewer(source(skpKernel([failing('empty')])))
    const result = await load(viewer, SKP)
    expect(result.state).toBe('empty')
    expect(viewer.state.kind).toBe('empty')
  })

  it('a failure in load_skp_begin is handled like one in a step', async () => {
    const script: Script = { ...HAPPY, begin: { phase: 'failed', done: 0, total: 0, reason: 'damaged' } }
    const kernel = skpKernel([script])
    const { viewer } = makeViewer(source(kernel))
    expect(await load(viewer, SKP)).toMatchObject({ state: 'error', error: 'damaged' })
    expect(count('step')).toBe(0)
    expect(h.log).toContain('cancel')
    expect(h.log).toContain(`free:${kernel.scenes[0].id}`)
  })

  it('skp-unsupported shows the host text', async () => {
    const { viewer } = makeViewer(source(skpKernel([failing('version')])))
    await load(viewer, SKP)
    expect(viewer.element.textContent).toContain('SKP-UNSUPPORTED-TEXT')
  })

  it('skp-unsupported shows the damaged text when the host supplies none', async () => {
    const strings = { ...STRINGS }
    delete (strings as { errorSkpUnsupported?: string }).errorSkpUnsupported
    const { viewer } = makeViewer(source(skpKernel([failing('version')])), strings)
    await load(viewer, SKP)
    expect(viewer.element.textContent).toContain(strings.errorDamaged)
  })

  it('the embed supplies the SketchUp texts in en, de, ar, ru and ja', () => {
    for (const locale of ['en', 'de', 'ar', 'ru', 'ja'] as const) {
      const strings = viewerStringsFrom(EMBED_STRINGS[locale]) as ViewerStrings & { errorSkpUnsupported?: string }
      expect(strings.errorSkpUnsupported, locale).toBeTruthy()
      expect(strings.errorSkpUnsupported).not.toBe(strings.errorDamaged)
    }
    const en = viewerStringsFrom(EMBED_STRINGS.en) as ViewerStrings & { errorSkpUnsupported?: string }
    expect(en.errorSkpUnsupported).toBe(
      "This SketchUp file can't be shown. Saving it again from SketchUp usually fixes that.",
    )
    expect(en.errorNotHew).toBe("This isn't a Hew or SketchUp file.")
    expect(en.errorTooLarge).toBe('This model is too large to show here.')
  })
})

// --------------------------------------------------------------- superseding

describe('SPEC(D21): a newer call cancels a SketchUp load in flight', () => {
  /** Runs a 60 ms-a-step import and calls `act` at its second pause (after
   *  the first step). */
  async function interrupted(act: (viewer: Extended) => void): Promise<{
    result: ViewerLoadResult
    kernel: ReturnType<typeof skpKernel>
    viewer: Extended
    seen: Seen[]
  }> {
    const kernel = skpKernel([{ ...HAPPY, stepMs: 60 }])
    const plainK = plainKernel()
    plain.loadKernel.mockResolvedValue(plainK)
    const { viewer, seen } = makeViewer(source(kernel))
    h.state.onPaint = (n) => {
      if (n === 2) act(viewer)
    }
    const result = await load(viewer, SKP)
    return { result, kernel, viewer, seen }
  }

  function expectCancelled(kernel: ReturnType<typeof skpKernel>): void {
    const scene = kernel.scenes[0]
    expect(count('step')).toBe(1)
    expect(h.log.lastIndexOf('cancel')).toBeGreaterThan(h.log.lastIndexOf('step'))
    expect(scene.freed).toBe(true)
    expect(count(`free:${scene.id}`)).toBe(1)
  }

  it('setLoading', async () => {
    const { result, kernel, viewer } = await interrupted((v) => v.setLoading())
    expect(result).toEqual({ state: 'superseded' })
    expectCancelled(kernel)
    expect(viewer.state.kind).toBe('loading')
  })

  it('showError', async () => {
    const { result, kernel, viewer } = await interrupted((v) => v.showError('fetch'))
    expect(result).toEqual({ state: 'superseded' })
    expectCancelled(kernel)
    expect(viewer.state).toEqual({ kind: 'error', error: 'fetch' })
  })

  it('dispose', async () => {
    const { result, kernel } = await interrupted((v) => v.dispose())
    expect(result).toEqual({ state: 'superseded' })
    expectCancelled(kernel)
  })

  it('a newer load, which then wins', async () => {
    let second: Promise<ViewerLoadResult> | null = null
    const { result, kernel, viewer } = await interrupted((v) => {
      second = load(v, HEW)
    })
    expect(result).toEqual({ state: 'superseded' })
    expectCancelled(kernel)
    expect(await second).toEqual({ state: 'ready', format: 'hew' })
    expect(viewer.state.kind).toBe('ready')
    expect(viewer.format).toBe('hew')
  })

  it('a newer load before the kernel arrived leaves no scene behind', async () => {
    const kernel = skpKernel([HAPPY])
    const skpSource = source(kernel)
    let release: (k: SkpViewerKernel) => void = () => {}
    skpSource.load.mockImplementationOnce(() => new Promise((resolve) => (release = resolve)))
    const { viewer } = makeViewer(skpSource)
    const first = load(viewer, SKP)
    await vi.waitFor(() => expect(skpSource.load).toHaveBeenCalled())
    viewer.setLoading()
    release(kernel)
    expect(await first).toEqual({ state: 'superseded' })
    expect(count('begin')).toBe(0)
    for (const scene of kernel.scenes) expect(scene.freed).toBe(true)
  })

  it('a newer call during the first paint frees the scene before it began', async () => {
    const kernel = skpKernel([HAPPY])
    const { viewer } = makeViewer(source(kernel))
    h.state.onPaint = (n) => {
      if (n === 1) viewer.setLoading()
    }
    expect(await load(viewer, SKP)).toEqual({ state: 'superseded' })
    expect(count('begin')).toBe(0)
    expect(kernel.scenes[0].freed).toBe(true)
  })
})

// --------------------------------------------------------------------- traps

describe('SPEC(D22): a trap discards the skp kernel', () => {
  const trap = (): WebAssembly.RuntimeError => new WebAssembly.RuntimeError('unreachable')

  it('createScene throwing a RuntimeError', async () => {
    const kernel = skpKernel(() => {
      throw trap()
    })
    const skpSource = source(kernel)
    const { viewer } = makeViewer(skpSource)
    const result = await load(viewer, SKP)
    expect(result).toEqual({ state: 'error', error: 'too-large' })
    expect(skpSource.discard).toHaveBeenCalledTimes(1)
    expect(skpSource.discard).toHaveBeenCalledWith(kernel)
    expect(console.warn).toHaveBeenCalled()
  })

  it.each([
    ['load_skp_begin, RuntimeError', { begin: trap() }],
    ['load_skp_begin, RangeError', { begin: new RangeError('out of memory') }],
    ['a step, RuntimeError', { step: { 1: trap() } }],
    ['a step, RangeError', { step: { 0: new RangeError('Array buffer allocation failed') } }],
  ])('%s drops the pending scene without calling into it', async (_, throwAt) => {
    const kernel = skpKernel([{ ...HAPPY, throwAt }])
    const skpSource = source(kernel)
    const { viewer } = makeViewer(skpSource)
    const result = await load(viewer, SKP)
    expect(result).toEqual({ state: 'error', error: 'too-large' })
    expect(skpSource.discard).toHaveBeenCalledWith(kernel)
    expect(console.warn).toHaveBeenCalled()
    // Not into a scene whose instance may be gone.
    expect(h.log).not.toContain('cancel')
    expect(h.log.some((e) => e.startsWith('free:'))).toBe(false)
    expect(viewer.element.getAttribute('data-error')).toBe('too-large')
  })

  it('another kind of error is not a trap', async () => {
    const kernel = skpKernel([{ ...HAPPY, throwAt: { step: { 0: new Error('something else') } } }])
    const skpSource = source(kernel)
    const { viewer } = makeViewer(skpSource)
    const result = await load(viewer, SKP)
    expect(result.state).toBe('error')
    expect(skpSource.discard).not.toHaveBeenCalled()
  })

  it('a later load asks the source again and gets the fresh kernel', async () => {
    const old = skpKernel([{ ...HAPPY, throwAt: { begin: trap() } }])
    const fresh = skpKernel([HAPPY])
    const skpSource = source(old, fresh)
    const { viewer } = makeViewer(skpSource)
    expect((await load(viewer, SKP)).state).toBe('error')
    expect(await load(viewer, SKP)).toMatchObject({ state: 'ready', format: 'skp' })
    expect(skpSource.load).toHaveBeenCalledTimes(2)
    expect(fresh.scenes).toHaveLength(1)
    expect(old.scenes[0].freed).toBe(false)
  })

  it('a .hew load after a skp trap runs on the plain kernel', async () => {
    const plainK = plainKernel()
    plain.loadKernel.mockResolvedValue(plainK)
    const old = skpKernel([{ ...HAPPY, throwAt: { begin: trap() } }])
    const { viewer } = makeViewer(source(old))
    await load(viewer, SKP)
    expect(await load(viewer, HEW)).toEqual({ state: 'ready', format: 'hew' })
    expect(plainK.scenes).toHaveLength(1)
  })

  it('SPEC(D20): another viewer keeps the scene it holds on the old instance', async () => {
    const old = skpKernel([HAPPY, { ...HAPPY, throwAt: { begin: trap() } }])
    const skpSource = source(old)
    const a = makeViewer(skpSource)
    const b = makeViewer(skpSource)
    expect((await load(a.viewer, SKP)).state).toBe('ready')
    expect((await load(b.viewer, SKP)).state).toBe('error')
    expect(skpSource.discard).toHaveBeenCalledWith(old)
    expect(a.viewer.state.kind).toBe('ready')
    expect(old.scenes[0].freed).toBe(false)
    a.viewer.dispose()
    expect(old.scenes[0].freed).toBe(true)
  })
})
