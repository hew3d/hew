// @vitest-environment jsdom
/**
 * `<hew-viewer>` in a page: what the element shows as it is put on the page,
 * moved and changed. The viewer is replaced by a fake so the test runs no
 * kernel; the element's own states are what is under test.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import './embed'

const fake = vi.hoisted(() => {
  const viewers: FakeViewer[] = []
  type State = { kind: 'loading' | 'ready' | 'empty' | 'error'; error?: string; progress?: number }
  type Result = { state: 'ready' | 'empty' | 'error' | 'superseded'; error?: string; format?: string; sketchupVersion?: string }
  /** What the next `load` calls do, first in first out; the default emits
   *  loading, then ready, as the real viewer does for a .hew. */
  const handlers: Array<(viewer: FakeViewer, bytes: Uint8Array) => Promise<Result>> = []
  class FakeViewer {
    readonly loads: Uint8Array[] = []
    readonly errors: string[] = []
    disposed = false
    state: State = { kind: 'loading' }
    format: string | undefined
    sketchupVersion: string | undefined
    constructor(
      readonly options: { onStateChange?: (state: State) => void; onRetry?: () => void },
    ) {
      viewers.push(this)
    }
    /** What the real viewer does on a state change. */
    emit(state: State): void {
      this.state = state
      this.options.onStateChange?.(state)
    }
    setLoading(): void {
      this.format = undefined
      this.sketchupVersion = undefined
      this.emit({ kind: 'loading' })
    }
    showError(error: string): void {
      this.errors.push(error)
      this.emit({ kind: 'error', error })
    }
    async load(bytes: Uint8Array): Promise<Result> {
      this.loads.push(bytes)
      const handler = handlers.shift()
      if (handler !== undefined) return handler(this, bytes)
      this.setLoading()
      this.format = 'hew'
      this.emit({ kind: 'ready' })
      return { state: 'ready', format: 'hew' }
    }
    dispose(): void {
      this.disposed = true
    }
    focus(): void {}
    setLength(): void {}
    setTheme(): void {}
    setStrings(): void {}
  }
  return { viewers, handlers, FakeViewer }
})

vi.mock('./ModelViewer', () => ({ ModelViewer: fake.FakeViewer }))
vi.mock('./loadViewerKernel', () => ({ loadViewerKernel: () => Promise.resolve() }))

const fetchMock = vi.fn(async (_input: URL | string, _init?: RequestInit) => new Response(new Uint8Array([1, 2, 3])))

/** The element's shadow root holds the placeholder while it shows. */
function showsPlaceholder(el: HTMLElement): boolean {
  return el.shadowRoot?.querySelector('.hewe-idle') != null
}

function fetchedUrls(): string[] {
  return fetchMock.mock.calls.map((call) => String(call[0]))
}

let elements: HTMLElement[] = []

function makeElement(attributes: Record<string, string>): HTMLElement {
  const el = document.createElement('hew-viewer')
  for (const [name, value] of Object.entries(attributes)) el.setAttribute(name, value)
  elements.push(el)
  return el
}

beforeEach(() => {
  fake.viewers.length = 0
  fake.handlers.length = 0
  fetchMock.mockReset()
  vi.stubGlobal('fetch', fetchMock)
})

afterEach(() => {
  for (const el of elements) el.remove()
  elements = []
  vi.unstubAllGlobals()
})

describe('<hew-viewer> when put on a page', () => {
  it('a non-autoload element shows the placeholder and fetches nothing', async () => {
    const el = makeElement({ src: 'a.hew' })
    document.body.appendChild(el)
    await new Promise((resolve) => setTimeout(resolve, 0))
    expect(showsPlaceholder(el)).toBe(true)
    expect(fake.viewers).toHaveLength(0)
    expect(fetchMock).not.toHaveBeenCalled()
  })

  it('an autoload element in a page loads its model', async () => {
    const el = makeElement({ src: 'a.hew', autoload: '' })
    document.body.appendChild(el)
    await vi.waitFor(() => expect(fake.viewers).toHaveLength(1))
    await vi.waitFor(() => expect(fake.viewers[0].loads).toHaveLength(1))
    expect(showsPlaceholder(el)).toBe(false)
  })

  it('a plain move of a loaded element keeps its viewer', async () => {
    const el = makeElement({ src: 'a.hew', autoload: '' })
    document.body.appendChild(el)
    await vi.waitFor(() => expect(fake.viewers[0]?.loads).toHaveLength(1))
    el.remove()
    document.body.appendChild(el)
    await new Promise((resolve) => setTimeout(resolve, 0))
    expect(fake.viewers).toHaveLength(1)
    expect(fake.viewers[0].disposed).toBe(false)
    expect(showsPlaceholder(el)).toBe(false)
    expect(fetchedUrls()).toEqual(['http://localhost/a.hew'])
  })

  it('an autoload element moved with a new src in one task loads the new model', async () => {
    const el = makeElement({ src: 'a.hew', autoload: '' })
    document.body.appendChild(el)
    await vi.waitFor(() => expect(fake.viewers[0]?.loads).toHaveLength(1))
    // Removed, given a new model, and put back in the same task.
    el.remove()
    el.setAttribute('src', 'b.hew')
    document.body.appendChild(el)
    await vi.waitFor(() => expect(fetchedUrls()).toContain('http://localhost/b.hew'))
    await vi.waitFor(() => expect(fake.viewers).toHaveLength(2))
    await vi.waitFor(() => expect(fake.viewers[1].loads).toHaveLength(1))
    expect(showsPlaceholder(el)).toBe(false)
  })
})

// ---------------------------------------------------------------------------
// SPEC(D26): load(), state and 'hew-viewer-state'
// (docs/design/skpwright-site-support.md). The element is assumed to learn of
// the viewer's state through the `onStateChange` option it gives `ModelViewer`
// and to read `format` and `sketchupVersion` off the viewer when it fires.
// ---------------------------------------------------------------------------

interface LoadResult {
  state: 'ready' | 'empty' | 'error' | 'superseded'
  error?: string
  format?: string
  sketchupVersion?: string
}

interface LoadableElement extends HTMLElement {
  load(source: unknown): Promise<LoadResult>
  readonly state: string
}

interface Later<T> {
  promise: Promise<T>
  resolve(value: T): void
}

function later<T>(): Later<T> {
  let resolve!: (value: T) => void
  const promise = new Promise<T>((r) => (resolve = r))
  return { promise, resolve }
}

const tick = (): Promise<void> => new Promise((resolve) => setTimeout(resolve, 0))

/** A load that stays open until the test settles it. Emits loading as the
 *  real viewer does, and nothing when it settles. */
function openLoad(): Later<LoadResult> {
  const pending = later<LoadResult>()
  fake.handlers.push(async (viewer) => {
    viewer.setLoading()
    return pending.promise
  })
  return pending
}

/** A load that ends as the real viewer ends one. */
function endsAs(end: { kind: 'ready' | 'empty'; format: string; sketchupVersion?: string } | { kind: 'error'; error: string }): void {
  fake.handlers.push(async (viewer) => {
    viewer.setLoading()
    if (end.kind === 'error') {
      viewer.emit({ kind: 'error', error: end.error })
      return { state: 'error', error: end.error }
    }
    viewer.format = end.format
    viewer.sketchupVersion = end.sketchupVersion
    viewer.emit({ kind: end.kind })
    return { state: end.kind, format: end.format, ...(end.sketchupVersion === undefined ? {} : { sketchupVersion: end.sketchupVersion }) }
  })
}

function connectedElement(attributes: Record<string, string> = {}): LoadableElement {
  const el = makeElement(attributes) as LoadableElement
  document.body.appendChild(el)
  return el
}

function bytesOf(...values: number[]): ArrayBuffer {
  return new Uint8Array(values).buffer
}

/** A Blob whose read is the test's. jsdom's own Blob may lack `arrayBuffer`. */
function blobReading(read: () => Promise<ArrayBuffer>): Blob {
  const blob = new Blob([new Uint8Array([9])])
  Object.defineProperty(blob, 'arrayBuffer', { value: read })
  return blob
}

interface StateEvent {
  state: string
  error?: string
  format?: string
  sketchupVersion?: string
}

function recordEvents(el: HTMLElement): StateEvent[] {
  const details: StateEvent[] = []
  el.addEventListener('hew-viewer-state', (event) => details.push((event as CustomEvent<StateEvent>).detail))
  return details
}

describe('SPEC(D26): load()', () => {
  it.each([
    ['a string', 'a.skp'],
    ['null', null],
    ['undefined', undefined],
    ['a plain object', {}],
    ['an array of numbers', [1, 2, 3]],
    ['a number', 42],
    ['a Response', new Response('x')],
  ])('rejects with a TypeError for %s', async (_, argument) => {
    const el = connectedElement()
    let promise: Promise<unknown>
    try {
      promise = el.load(argument)
    } catch {
      throw new Error('load() threw instead of rejecting')
    }
    await expect(promise).rejects.toBeInstanceOf(TypeError)
    expect(fake.viewers).toHaveLength(0)
  })

  it('takes a Blob, an ArrayBuffer and any ArrayBufferView', async () => {
    const el = connectedElement()
    const buffer = bytesOf(1, 2, 3, 4)
    await el.load(buffer)
    await el.load(new Uint8Array(buffer))
    await el.load(new DataView(buffer, 1, 2))
    await el.load(blobReading(async () => bytesOf(7, 8)))
    const [viewer] = fake.viewers
    expect(fake.viewers).toHaveLength(1)
    expect(viewer.loads).toHaveLength(4)
    expect(Array.from(viewer.loads[0])).toEqual([1, 2, 3, 4])
    expect(Array.from(viewer.loads[2])).toEqual([2, 3])
    expect(Array.from(viewer.loads[3])).toEqual([7, 8])
  })

  it('hands the caller buffer to the viewer without copying or detaching it', async () => {
    const el = connectedElement()
    const buffer = bytesOf(1, 2, 3, 4)
    await el.load(buffer)
    expect(fake.viewers[0].loads[0].buffer).toBe(buffer)
    expect(buffer.byteLength).toBe(4)
    const view = new Uint8Array(bytesOf(5, 6, 7, 8, 9), 1, 3)
    await el.load(view)
    expect(fake.viewers[0].loads[1].buffer).toBe(view.buffer)
    expect(fake.viewers[0].loads[1].byteOffset).toBe(1)
    expect(fake.viewers[0].loads[1].byteLength).toBe(3)
  })

  it('activates the viewer without fetching src, placeholder gone, and resolves what the viewer resolved', async () => {
    const el = connectedElement({ src: 'a.hew' })
    expect(showsPlaceholder(el)).toBe(true)
    endsAs({ kind: 'ready', format: 'skp', sketchupVersion: 'SketchUp 2019' })
    const result = await el.load(bytesOf(1, 2))
    expect(result).toEqual({ state: 'ready', format: 'skp', sketchupVersion: 'SketchUp 2019' })
    expect(fetchMock).not.toHaveBeenCalled()
    expect(showsPlaceholder(el)).toBe(false)
    expect(fake.viewers).toHaveLength(1)
  })

  it('passes an error result through and shows state error', async () => {
    const el = connectedElement()
    endsAs({ kind: 'error', error: 'damaged' })
    expect(await el.load(bytesOf(1))).toEqual({ state: 'error', error: 'damaged' })
    expect(el.state).toBe('error')
  })

  it('never rejects: a viewer that throws resolves an error', async () => {
    const el = connectedElement()
    fake.handlers.push(async () => {
      throw new Error('boom')
    })
    const result = await el.load(bytesOf(1))
    expect(result.state).toBe('error')
  })

  it('a detached buffer shows error damaged, fires the event and offers Try again', async () => {
    const el = connectedElement()
    const events = recordEvents(el)
    const buffer = new Uint8Array([1, 2, 3]).buffer
    structuredClone(buffer, { transfer: [buffer] })
    expect(buffer.byteLength).toBe(0)
    const result = await el.load(buffer)
    expect(result).toEqual({ state: 'error', error: 'damaged' })
    expect(fake.viewers[0].errors).toEqual(['damaged'])
    expect(el.state).toBe('error')
    expect(events.at(-1)).toEqual({ state: 'error', error: 'damaged' })
    expect(fake.viewers[0].options.onRetry).toBeTypeOf('function')
  })

  it('an element that is not connected resolves superseded and shows nothing', async () => {
    const el = makeElement({ src: 'a.hew' }) as LoadableElement
    expect(await el.load(bytesOf(1))).toEqual({ state: 'superseded' })
    expect(fake.viewers).toHaveLength(0)
    expect(el.state).toBe('idle')
    expect(fetchMock).not.toHaveBeenCalled()
  })

  it('a Blob that cannot be read shows error fetch', async () => {
    const el = connectedElement()
    const result = await el.load(
      blobReading(async () => {
        throw new DOMException('gone', 'NotReadableError')
      }),
    )
    expect(result).toEqual({ state: 'error', error: 'fetch' })
    expect(fake.viewers[0].errors).toEqual(['fetch'])
    expect(el.state).toBe('error')
    expect(fake.viewers[0].loads).toHaveLength(0)
  })
})

describe('SPEC(D26): load() superseded', () => {
  it('a newer load() resolves the older one superseded, and the newer one wins', async () => {
    const el = connectedElement()
    const first = openLoad()
    const older = el.load(bytesOf(1))
    await tick()
    endsAs({ kind: 'ready', format: 'skp', sketchupVersion: 'SketchUp 8' })
    const newer = await el.load(bytesOf(2))
    expect(newer).toMatchObject({ state: 'ready', format: 'skp' })
    first.resolve({ state: 'ready', format: 'hew' })
    expect(await older).toEqual({ state: 'superseded' })
    expect(el.state).toBe('ready')
  })

  it('a newer load() while an older Blob is still being read: the older never reaches the viewer', async () => {
    const el = connectedElement()
    const slow = later<ArrayBuffer>()
    const older = el.load(blobReading(() => slow.promise))
    await tick()
    await el.load(bytesOf(2))
    slow.resolve(bytesOf(1))
    expect(await older).toEqual({ state: 'superseded' })
    expect(fake.viewers[0].loads.map((b) => Array.from(b))).toEqual([[2]])
  })

  it('load() aborts a src fetch in flight, whose model is then never shown', async () => {
    const response = later<Response>()
    let signal: AbortSignal | undefined
    fetchMock.mockImplementationOnce(async (_input, init) => {
      signal = init?.signal ?? undefined
      return response.promise
    })
    const el = connectedElement({ src: 'a.hew', autoload: '' })
    await vi.waitFor(() => expect(fetchMock).toHaveBeenCalledTimes(1))
    await el.load(bytesOf(5))
    expect(signal?.aborted).toBe(true)
    response.resolve(new Response(new Uint8Array([1, 2, 3])))
    await tick()
    await tick()
    expect(fake.viewers).toHaveLength(1)
    expect(fake.viewers[0].loads.map((b) => Array.from(b))).toEqual([[5]])
  })

  it('a src change during a load() resets the element and resolves the load superseded', async () => {
    const el = connectedElement({ src: 'a.hew' })
    const open = openLoad()
    const pending = el.load(bytesOf(1))
    await tick()
    el.setAttribute('src', 'b.hew')
    expect(showsPlaceholder(el)).toBe(true)
    expect(fake.viewers[0].disposed).toBe(true)
    open.resolve({ state: 'ready', format: 'skp' })
    expect(await pending).toEqual({ state: 'superseded' })
    expect(el.state).toBe('idle')
  })

  it('removal from the page during a load() resolves it superseded', async () => {
    const el = connectedElement()
    const open = openLoad()
    const pending = el.load(bytesOf(1))
    await tick()
    el.remove()
    await tick()
    expect(fake.viewers[0].disposed).toBe(true)
    open.resolve({ state: 'ready', format: 'skp' })
    expect(await pending).toEqual({ state: 'superseded' })
    expect(el.state).toBe('idle')
  })

  it('removal while a Blob is being read resolves superseded and never loads', async () => {
    const el = connectedElement()
    const slow = later<ArrayBuffer>()
    const pending = el.load(blobReading(() => slow.promise))
    await tick()
    el.remove()
    await tick()
    slow.resolve(bytesOf(1))
    expect(await pending).toEqual({ state: 'superseded' })
    expect(fake.viewers.every((v) => v.loads.length === 0)).toBe(true)
  })
})

describe('SPEC(D26): the kept source and "Try again"', () => {
  /** The "Try again" the element gave the viewer. */
  const retry = (viewer: { options: { onRetry?: () => void } }): void => {
    expect(viewer.options.onRetry).toBeTypeOf('function')
    viewer.options.onRetry?.()
  }

  it('after a load() that ended in an error, Try again reruns it with the same bytes', async () => {
    const el = connectedElement({ src: 'a.hew' })
    const buffer = bytesOf(1, 2, 3)
    endsAs({ kind: 'error', error: 'damaged' })
    await el.load(buffer)
    endsAs({ kind: 'ready', format: 'skp', sketchupVersion: 'SketchUp 2019' })
    retry(fake.viewers[0])
    await vi.waitFor(() => expect(fake.viewers[0].loads).toHaveLength(2))
    expect(fake.viewers[0].loads[1].buffer).toBe(buffer)
    // Not the src fetch.
    expect(fetchMock).not.toHaveBeenCalled()
    await vi.waitFor(() => expect(el.state).toBe('ready'))
  })

  it('the same kept bytes run again for each Try again, and the bytes are never detached', async () => {
    const el = connectedElement()
    const buffer = bytesOf(1, 2, 3)
    endsAs({ kind: 'error', error: 'damaged' })
    endsAs({ kind: 'error', error: 'damaged' })
    endsAs({ kind: 'error', error: 'damaged' })
    await el.load(buffer)
    retry(fake.viewers[0])
    await vi.waitFor(() => expect(fake.viewers[0].loads).toHaveLength(2))
    await vi.waitFor(() => expect(el.state).toBe('error'))
    retry(fake.viewers[0])
    await vi.waitFor(() => expect(fake.viewers[0].loads).toHaveLength(3))
    expect(buffer.byteLength).toBe(3)
  })

  it('a Blob source is read again on Try again', async () => {
    const el = connectedElement()
    const read = vi.fn(async () => bytesOf(4, 5))
    endsAs({ kind: 'error', error: 'damaged' })
    await el.load(blobReading(read))
    retry(fake.viewers[0])
    await vi.waitFor(() => expect(fake.viewers[0].loads).toHaveLength(2))
    expect(Array.from(fake.viewers[0].loads[1])).toEqual([4, 5])
  })

  it('a newer load() replaces the kept source', async () => {
    const el = connectedElement()
    endsAs({ kind: 'error', error: 'damaged' })
    await el.load(bytesOf(1))
    endsAs({ kind: 'error', error: 'damaged' })
    await el.load(bytesOf(2))
    retry(fake.viewers[0])
    await vi.waitFor(() => expect(fake.viewers[0].loads).toHaveLength(3))
    expect(Array.from(fake.viewers[0].loads[2])).toEqual([2])
  })

  it('a source is cleared on ready: Try again then runs the src fetch', async () => {
    const el = connectedElement({ src: 'a.hew' })
    endsAs({ kind: 'ready', format: 'skp' })
    await el.load(bytesOf(1))
    retry(fake.viewers[0])
    await vi.waitFor(() => expect(fetchedUrls()).toEqual(['http://localhost/a.hew']))
    expect(fake.viewers[0].loads.map((b) => Array.from(b))).not.toContainEqual([1, 1])
  })

  it('a src change clears the kept source: the next viewer retries the src fetch', async () => {
    const el = connectedElement({ src: 'a.hew' })
    endsAs({ kind: 'error', error: 'damaged' })
    await el.load(bytesOf(1))
    el.setAttribute('src', 'b.hew')
    el.shadowRoot?.querySelector<HTMLButtonElement>('.hewe-start')?.click()
    await vi.waitFor(() => expect(fake.viewers).toHaveLength(2))
    await vi.waitFor(() => expect(fake.viewers[1].loads).toHaveLength(1))
    retry(fake.viewers[1])
    await vi.waitFor(() => expect(fake.viewers[1].loads).toHaveLength(2))
    expect(fetchedUrls()).toEqual(['http://localhost/b.hew', 'http://localhost/b.hew'])
  })

  it('after a src fetch fails, Try again fetches again, as today', async () => {
    fetchMock.mockImplementationOnce(async () => new Response('no', { status: 404 }))
    connectedElement({ src: 'a.hew', autoload: '' })
    await vi.waitFor(() => expect(fake.viewers[0]?.errors).toEqual(['fetch']))
    fake.viewers[0].options.onRetry?.()
    await vi.waitFor(() => expect(fake.viewers[0].loads).toHaveLength(1))
    expect(fetchedUrls()).toHaveLength(2)
  })
})

describe('SPEC(D26): state', () => {
  it('is idle while the element shows its placeholder', async () => {
    const el = connectedElement({ src: 'a.hew' })
    expect(el.state).toBe('idle')
    // Even before it is connected.
    expect((makeElement({}) as LoadableElement).state).toBe('idle')
  })

  it('follows the viewer: loading, ready, empty, error', async () => {
    const el = connectedElement()
    const open = openLoad()
    const pending = el.load(bytesOf(1))
    await tick()
    expect(el.state).toBe('loading')
    open.resolve({ state: 'ready' })
    await pending
    fake.viewers[0].emit({ kind: 'ready' })
    expect(el.state).toBe('ready')
    fake.viewers[0].emit({ kind: 'empty' })
    expect(el.state).toBe('empty')
    fake.viewers[0].emit({ kind: 'error', error: 'damaged' })
    expect(el.state).toBe('error')
  })

  it('is idle again after a src change and after removal', async () => {
    const el = connectedElement({ src: 'a.hew', autoload: '' })
    await vi.waitFor(() => expect(el.state).toBe('ready'))
    el.setAttribute('src', 'b.hew')
    expect(el.state).toBe('loading')
    el.removeAttribute('autoload')
    el.remove()
    await tick()
    expect(el.state).toBe('idle')
  })
})

describe("SPEC(D26): the 'hew-viewer-state' event", () => {
  it('bubbles and is composed, so a listener on the document hears it', async () => {
    const heard: Event[] = []
    const onDocument = (event: Event): void => void heard.push(event)
    document.addEventListener('hew-viewer-state', onDocument)
    try {
      const el = connectedElement()
      await el.load(bytesOf(1))
      expect(heard.length).toBeGreaterThan(0)
      for (const event of heard) {
        expect(event).toBeInstanceOf(CustomEvent)
        expect(event.bubbles).toBe(true)
        expect(event.composed).toBe(true)
        expect(event.target).toBe(el)
      }
    } finally {
      document.removeEventListener('hew-viewer-state', onDocument)
    }
  })

  it('a SketchUp load fires loading, then ready with its format and version', async () => {
    const el = connectedElement()
    const events = recordEvents(el)
    endsAs({ kind: 'ready', format: 'skp', sketchupVersion: 'SketchUp 2019' })
    await el.load(bytesOf(1))
    expect(events).toEqual([
      { state: 'loading' },
      { state: 'ready', format: 'skp', sketchupVersion: 'SketchUp 2019' },
    ])
  })

  it('a .hew carries its format and no version; an empty one carries both', async () => {
    const el = connectedElement()
    const events = recordEvents(el)
    await el.load(bytesOf(1))
    expect(events[events.length - 1]).toEqual({ state: 'ready', format: 'hew' })
    endsAs({ kind: 'empty', format: 'skp', sketchupVersion: 'SketchUp 8' })
    await el.load(bytesOf(2))
    expect(events[events.length - 1]).toEqual({ state: 'empty', format: 'skp', sketchupVersion: 'SketchUp 8' })
  })

  it('an error carries its kind', async () => {
    const el = connectedElement()
    const events = recordEvents(el)
    endsAs({ kind: 'error', error: 'skp-unsupported' })
    await el.load(bytesOf(1))
    expect(events).toEqual([{ state: 'loading' }, { state: 'error', error: 'skp-unsupported' }])
  })

  it('fires only when state or error changes, and not for progress', async () => {
    const el = connectedElement()
    const events = recordEvents(el)
    const open = openLoad()
    const pending = el.load(bytesOf(1))
    await tick()
    const viewer = fake.viewers[0]
    expect(events).toHaveLength(1)
    for (const progress of [0, 0.25, 0.5, 0.95]) viewer.emit({ kind: 'loading', progress })
    expect(events).toHaveLength(1)
    viewer.emit({ kind: 'error', error: 'damaged' })
    viewer.emit({ kind: 'error', error: 'damaged' })
    expect(events).toHaveLength(2)
    viewer.emit({ kind: 'error', error: 'too-large' })
    expect(events).toHaveLength(3)
    expect(events[2]).toEqual({ state: 'error', error: 'too-large' })
    viewer.emit({ kind: 'ready' })
    viewer.emit({ kind: 'ready' })
    expect(events).toHaveLength(4)
    open.resolve({ state: 'ready' })
    await pending
    expect(events).toHaveLength(4)
  })

  it('fires idle on a reset, once, and nothing when there was nothing to reset', async () => {
    const el = connectedElement({ src: 'a.hew' })
    const events = recordEvents(el)
    el.setAttribute('src', 'b.hew')
    // Still the placeholder: no viewer, no change.
    expect(events).toEqual([])
    await el.load(bytesOf(1))
    events.length = 0
    el.setAttribute('src', 'c.hew')
    expect(events).toEqual([{ state: 'idle' }])
    el.setAttribute('src', 'd.hew')
    expect(events).toEqual([{ state: 'idle' }])
  })

  it('fires nothing for the element being put on the page', async () => {
    const el = makeElement({ src: 'a.hew' })
    const events = recordEvents(el)
    document.body.appendChild(el)
    await tick()
    expect(events).toEqual([])
  })

  it('fires nothing on removal from the page', async () => {
    const el = connectedElement()
    const events = recordEvents(el)
    await el.load(bytesOf(1))
    const before = events.length
    expect(before).toBeGreaterThan(0)
    el.remove()
    await tick()
    expect(events).toHaveLength(before)
  })

  it('a src load fires the same pair', async () => {
    const el = makeElement({ src: 'a.hew', autoload: '' })
    const events = recordEvents(el)
    document.body.appendChild(el)
    await vi.waitFor(() => expect(events.length).toBe(2))
    expect(events).toEqual([{ state: 'loading' }, { state: 'ready', format: 'hew' }])
  })
})
