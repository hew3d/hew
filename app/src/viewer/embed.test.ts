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
  class FakeViewer {
    readonly loads: Uint8Array[] = []
    disposed = false
    constructor(readonly options: unknown) {
      viewers.push(this)
    }
    setLoading(): void {}
    showError(): void {}
    async load(bytes: Uint8Array): Promise<void> {
      this.loads.push(bytes)
    }
    dispose(): void {
      this.disposed = true
    }
    focus(): void {}
    setLength(): void {}
    setTheme(): void {}
    setStrings(): void {}
  }
  return { viewers, FakeViewer }
})

vi.mock('./ModelViewer', () => ({ ModelViewer: fake.FakeViewer }))
vi.mock('./loadViewerKernel', () => ({ loadViewerKernel: () => Promise.resolve() }))

const fetchMock = vi.fn(async (_input: URL | string) => new Response(new Uint8Array([1, 2, 3])))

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
  fetchMock.mockClear()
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
