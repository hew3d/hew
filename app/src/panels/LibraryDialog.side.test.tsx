/* oxlint-disable lingui/no-unlocalized-strings -- test fixtures */
/**
 * The Library window's two sides (docs/design/plugins/LIBRARY-PLUGINS-SIDE.md,
 * D1 to D6, D12 to D15, D30 frame half): the switch, its gate, what stays with
 * `LibraryDialog`, and what it asks of the `pluginsSide` loader root. The root
 * is a stand-in here, so these tests pin the frame and not the Plugins views.
 */
import { act, fireEvent, render, screen, within } from '@testing-library/react'
import { lazy, useEffect, type ComponentType, type PointerEvent as ReactPointerEvent } from 'react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { LibraryDialog, loadColWidths, persistColWidths, type LibraryDialogProps } from './LibraryDialog'
import type { SourcesBinding } from '../library/sourcesDeps'
import { makeEnv } from '../library/sourcesTestKit'
import { requiresPreview } from '../test/requiresPreview'

/** What `LibraryDialog` hands the root. */
interface SideProps {
  variant: 'window' | 'modal'
  colWidths: { sidebar: number; detail: number }
  onResizeSidebar(e: ReactPointerEvent): void
  onResizeDetail(e: ReactPointerEvent): void
  query: string
  onLockChange(locked: boolean): void
}

const seam = vi.hoisted(() => ({
  /** The plugins switch (`loaderEnabled('plugins')`). */
  on: true,
  /** Whether the loader root exists (it is null in a production build). */
  present: true,
  Side: null as unknown,
  props: null as unknown,
  mounts: 0,
  unmounts: 0,
  claimEscape: false,
}))

vi.mock('../preview', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../preview')>()
  return { ...actual, loaderEnabled: (id: string) => (id === 'plugins' ? seam.on : actual.loaderEnabled(id)) }
})
vi.mock('../preview/loaderRoots', async (importOriginal) => {
  const actual = await importOriginal<Record<string, unknown>>()
  return {
    ...actual,
    get pluginsSide() {
      return seam.present ? { label: 'Plugins', searchPlaceholder: 'Search plugins…', Side: seam.Side } : null
    },
  }
})

const files = vi.hoisted(() => new Map<string, Uint8Array>())
vi.mock('../io/libraryStore', () => ({
  libraryStore: () => ({
    available: () => true,
    folderInfo: async () => ({ path: '~/Hew Library' }),
    chooseFolder: async () => null,
    list: async () => Array.from(files, ([fileName, bytes]) => ({ fileName, size: bytes.length, mtimeMs: 1 })),
    read: async (f: string) => files.get(f)!,
    write: async () => {},
    remove: async () => {},
    readThumbnail: async () => null,
    writeThumbnail: async () => {},
    reveal: async () => {},
    capabilities: () => ({ canReveal: false, canChooseFolder: true, canDownload: false }),
    webStorage: async () => ({ mode: 'browser', needsReconnect: false }),
    subscribe: () => () => {},
  }),
}))
vi.mock('./library/gridMeasure', () => ({ measureGridColumns: () => 3 }))
vi.mock('../library/profiles', () => ({
  bundledProfiles: async () => [],
  profileShapeOfBytes: async () => null,
  profileThumbnailPng: async () => new Uint8Array(),
}))
vi.mock('../library/itemFiles', () => ({
  readItemSummary: async (bytes: Uint8Array) => {
    const name = new TextDecoder().decode(bytes)
    return {
      format_version: 1, objects: 1, materials: 0, components: 1, instances: 1, groups: 0,
      world_sketches: 0, annotations: 0, guides: 0, first_component_name: null,
      first_component_sid: null, first_root_name: null,
      doc_attrs: { 'hew.library': { id: `id-${name}`, name } },
      material_entries: [], profile_chain_only: false,
    }
  },
  renderItemThumbnail: async () => null,
  updateItemMeta: async (bytes: Uint8Array) => bytes,
  readItemAsset: async () => new Uint8Array(),
  sha256Hex: async (bytes: Uint8Array) => `hash-${new TextDecoder().decode(bytes)}`,
}))
vi.mock('../viewer/ModelViewer', () => ({
  ModelViewer: class {
    element = document.createElement('div')
    constructor(options: { container: HTMLElement }) { options.container.appendChild(this.element) }
    focus() {}
    load() { return Promise.resolve() }
    handleEscape() { return false }
    setTheme() {}
    setLength() {}
    setStrings() {}
    dispose() { this.element.remove() }
  },
}))

URL.createObjectURL = () => 'blob:mock'
URL.revokeObjectURL = () => {}

function StubSide(props: SideProps) {
  seam.props = props
  useEffect(() => {
    seam.mounts += 1
    // The root claims Escape before the dialog's document listener runs.
    const claim = (e: KeyboardEvent) => {
      if (e.key === 'Escape' && seam.claimEscape) e.preventDefault()
    }
    document.addEventListener('keydown', claim, true)
    return () => {
      seam.unmounts += 1
      document.removeEventListener('keydown', claim, true)
    }
  }, [])
  return (
    <div data-testid="stub-side">
      <button type="button" onClick={() => props.onLockChange(true)}>stub lock</button>
      <button type="button" onClick={() => props.onLockChange(false)}>stub unlock</button>
      <span data-testid="stub-resize-sidebar" onPointerDown={props.onResizeSidebar} />
      <span data-testid="stub-resize-detail" onPointerDown={props.onResizeDetail} />
    </div>
  )
}

const sideProps = () => seam.props as SideProps
const stub = () => screen.queryByTestId('stub-side')

function baseProps(over: Partial<LibraryDialogProps> = {}): LibraryDialogProps {
  return {
    open: true, onClose: vi.fn(), placements: {}, onInsert: vi.fn(), onOpenAsDocument: vi.fn(),
    onPaintWith: vi.fn(), onAddToPalette: vi.fn(), ...over,
  }
}
const request = (side: 'library' | 'plugins', seq: number) => ({ sideRequest: { side, seq } }) as Partial<LibraryDialogProps>

const switchEl = () => screen.queryByTestId('library-side-switch')
const segment = (name: 'Library' | 'Plugins') => within(screen.getByTestId('library-side-switch')).getByRole('button', { name })
const selected = () => document.querySelector('[role="option"][aria-selected="true"]')?.textContent
const searchBox = () => screen.getByRole('textbox', { name: /^search/i }) as HTMLInputElement

async function ready(over: Partial<LibraryDialogProps> = {}) {
  const p = baseProps(over)
  const view = render(<LibraryDialog {...p} />)
  await screen.findByRole('listbox')
  await vi.waitFor(() => expect(document.querySelector('.hwlib__detail:not(.hwlib__detail--empty)')).not.toBeNull())
  return { ...view, p }
}
const toPlugins = () => fireEvent.click(segment('Plugins'))
const toLibrary = () => fireEvent.click(segment('Library'))

function pointer(el: EventTarget, type: string, clientX: number) {
  fireEvent(el as Element, new MouseEvent(type, { bubbles: true, cancelable: true, clientX }))
}

beforeEach(() => {
  files.clear()
  for (const n of ['Chair', 'Hinge', 'Table']) files.set(`${n}.hew`, new TextEncoder().encode(n))
  seam.on = true
  seam.present = true
  seam.Side = StubSide as ComponentType<SideProps>
  seam.props = null
  seam.mounts = 0
  seam.unmounts = 0
  seam.claimEscape = false
  localStorage.removeItem('hew.library.view')
  localStorage.removeItem('hew.library.colWidths')
})
afterEach(() => vi.restoreAllMocks())

describe('with the Plugins side unavailable', () => {
  it.each([
    ['the switch off', () => { seam.on = false }],
    ['no loader root', () => { seam.present = false }],
  ])('draws no switch and stays on Library, even when Plugins is asked for (%s)', async (_n, arrange) => {
    arrange()
    await ready(request('plugins', 1))
    expect(switchEl()).toBeNull()
    expect(stub()).toBeNull()
    expect(screen.getByRole('textbox', { name: 'Search the library' })).toHaveAttribute('placeholder', 'Search name or keyword…')
    expect(screen.getByRole('radiogroup', { name: 'Scope' })).toBeInTheDocument()
  })
})

describe('the Library | Plugins switch', () => {
  beforeEach((ctx) => requiresPreview(ctx, 'plugins'))

  it('sits in the header after the label in the modal variant, with Library pressed', async () => {
    await ready()
    const header = document.querySelector('.hwlib__header')!
    expect(header.contains(switchEl())).toBe(true)
    expect(header.querySelector('.hwlib__label')!.compareDocumentPosition(switchEl()!) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
    expect(segment('Library')).toHaveAttribute('aria-pressed', 'true')
    expect(segment('Plugins')).toHaveAttribute('aria-pressed', 'false')
    expect(stub()).toBeNull()
  })

  it('sits at the top of the sidebar, above the search box, in the window variant', async () => {
    await ready({ variant: 'window' })
    expect(document.querySelector('.hwlib__sidebar')!.contains(switchEl())).toBe(true)
    expect(switchEl()!.compareDocumentPosition(searchBox()) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
    toPlugins()
    expect(document.querySelector('.hwlib__sidebar')!.contains(switchEl())).toBe(true)
    expect(switchEl()!.compareDocumentPosition(searchBox()) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
    expect(sideProps().variant).toBe('window')
  })

  it.each(['modal', 'window'] as const)('swaps the Library’s sidebar, center, detail and footer for the root (%s)', async (variant) => {
    await ready({ variant })
    toPlugins()
    expect(stub()).toBeInTheDocument()
    expect(segment('Plugins')).toHaveAttribute('aria-pressed', 'true')
    expect(sideProps().variant).toBe(variant)
    expect(screen.queryByRole('tablist', { name: 'Category' })).toBeNull()
    expect(screen.queryByRole('radiogroup', { name: 'Scope' })).toBeNull()
    expect(screen.queryByRole('group', { name: 'View' })).toBeNull()
    expect(screen.queryByRole('listbox')).toBeNull()
    expect(screen.queryByText('Collections')).toBeNull()
    expect(document.querySelector('.hwlib__detail')).toBeNull()
    expect(document.querySelector('.hwlib__footer-path')).toBeNull()
  })

  it('keeps the Library’s category, search text and selection; the root is remounted each time', async () => {
    await ready()
    fireEvent.click(screen.getByRole('tab', { name: /^models/i }))
    fireEvent.click(screen.getByRole('tab', { name: /^components/i }))
    fireEvent.change(searchBox(), { target: { value: 'i' } })
    fireEvent.click(within(screen.getByRole('listbox')).getByText('Hinge'))
    toPlugins()
    expect(seam.mounts).toBe(1)
    toLibrary()
    expect(seam.unmounts).toBe(1)
    expect(stub()).toBeNull()
    expect(screen.getByRole('tab', { name: /^components/i })).toHaveAttribute('aria-selected', 'true')
    expect(searchBox().value).toBe('i')
    expect(selected()).toContain('Hinge')
    toPlugins()
    expect(seam.mounts).toBe(2)
  })

  it('shows "Loading…" while the root is still loading', async () => {
    seam.Side = lazy(() => new Promise<{ default: ComponentType }>(() => {}))
    await ready()
    toPlugins()
    expect(screen.getByText('Loading…')).toBeInTheDocument()
    expect(segment('Library')).toBeInTheDocument()
    expect(searchBox()).toHaveAttribute('placeholder', 'Search plugins…')
  })
})

describe('the shared search box', () => {
  beforeEach((ctx) => requiresPreview(ctx, 'plugins'))

  it.each(['modal', 'window'] as const)('is one input, holding a separate text for plugins, with focus on arrival (%s)', async (variant) => {
    await ready({ variant })
    fireEvent.change(searchBox(), { target: { value: 'ch' } })
    ;(document.activeElement as HTMLElement | null)?.blur()
    toPlugins()
    expect(screen.getAllByRole('textbox', { name: /^search/i })).toHaveLength(1)
    expect(searchBox()).toHaveAttribute('placeholder', 'Search plugins…')
    expect(searchBox()).toHaveAttribute('aria-label', 'Search plugins…')
    expect(searchBox().value).toBe('')
    expect(sideProps().query).toBe('')
    expect(document.activeElement).toBe(searchBox())
    fireEvent.change(searchBox(), { target: { value: 'cut' } })
    expect(sideProps().query).toBe('cut')
    toLibrary()
    expect(searchBox().value).toBe('ch')
    expect(searchBox()).toHaveAttribute('aria-label', 'Search the library')
  })

  it('takes focus when the side arrives by request', async () => {
    const { rerender, p } = await ready()
    ;(document.activeElement as HTMLElement | null)?.blur()
    rerender(<LibraryDialog {...p} {...request('plugins', 1)} />)
    expect(document.activeElement).toBe(searchBox())
  })
})

describe('side requests', () => {
  beforeEach((ctx) => requiresPreview(ctx, 'plugins'))

  it('starts on Plugins when mounted with a request for it', async () => {
    render(<LibraryDialog {...baseProps(request('plugins', 1))} />)
    expect(await screen.findByTestId('stub-side')).toBeInTheDocument()
  })

  it('applies a request when it changes, and only then', async () => {
    const { rerender, p } = await ready()
    rerender(<LibraryDialog {...p} {...request('plugins', 1)} />)
    expect(stub()).toBeInTheDocument()
    toLibrary()
    // The same request again (any re-render of the host) changes nothing.
    rerender(<LibraryDialog {...p} {...request('plugins', 1)} />)
    expect(stub()).toBeNull()
    rerender(<LibraryDialog {...p} {...request('plugins', 2)} />)
    expect(stub()).toBeInTheDocument()
    rerender(<LibraryDialog {...p} {...request('library', 3)} />)
    expect(stub()).toBeNull()
  })

  it('a repeated request while on Plugins leaves the root mounted', async () => {
    const p = baseProps(request('plugins', 1))
    const { rerender } = render(<LibraryDialog {...p} />)
    await screen.findByTestId('stub-side')
    rerender(<LibraryDialog {...p} {...request('plugins', 2)} />)
    expect(stub()).toBeInTheDocument()
    expect(seam.unmounts).toBe(0)
  })

  it('opening with a new request opens on Plugins; reopening without one opens on Library', async () => {
    const p = baseProps()
    const { rerender } = render(<LibraryDialog {...p} open={false} />)
    rerender(<LibraryDialog {...p} {...request('plugins', 1)} open />)
    expect(await screen.findByTestId('stub-side')).toBeInTheDocument()
    rerender(<LibraryDialog {...p} {...request('plugins', 1)} open={false} />)
    rerender(<LibraryDialog {...p} {...request('plugins', 1)} open />)
    expect(stub()).toBeNull()
    expect(segment('Library')).toHaveAttribute('aria-pressed', 'true')
  })

  it('a side chosen by click is not remembered across closing', async () => {
    const { rerender, p } = await ready()
    toPlugins()
    rerender(<LibraryDialog {...p} open={false} />)
    rerender(<LibraryDialog {...p} open />)
    expect(stub()).toBeNull()
  })
})

describe('the switch is inert', () => {
  beforeEach((ctx) => requiresPreview(ctx, 'plugins'))

  it('while the root reports itself locked', async () => {
    await ready()
    toPlugins()
    fireEvent.click(screen.getByText('stub lock'))
    expect(segment('Library')).toBeDisabled()
    expect(segment('Plugins')).toBeDisabled()
    toLibrary()
    expect(stub()).toBeInTheDocument()
    fireEvent.click(screen.getByText('stub unlock'))
    expect(segment('Library')).toBeEnabled()
    toLibrary()
    expect(stub()).toBeNull()
  })

  it('and the lock does not outlive closing the dialog', async () => {
    const { rerender, p } = await ready()
    toPlugins()
    fireEvent.click(screen.getByText('stub lock'))
    rerender(<LibraryDialog {...p} open={false} />)
    rerender(<LibraryDialog {...p} open />)
    expect(segment('Plugins')).toBeEnabled()
  })

  const overlays: [string, () => void, () => void][] = [
    ['an item menu', () => fireEvent.click(screen.getByRole('button', { name: 'Chair actions' })), () => fireEvent.keyDown(document, { key: 'Escape' })],
    ['the delete confirmation', () => fireEvent.click(screen.getByRole('button', { name: /delete from library/i })), () => fireEvent.click(screen.getByRole('button', { name: /^cancel$/i }))],
    ['the new-collection input', () => fireEvent.click(screen.getByRole('button', { name: /new collection/i })), () => fireEvent.keyDown(screen.getByRole('textbox', { name: 'New collection name' }), { key: 'Escape' })],
    ['the 3D viewer', () => fireEvent.click(screen.getByTestId('library-view-3d')), () => fireEvent.keyDown(document, { key: 'Escape' })],
  ]

  it.each(overlays)('while %s is open, and a request for Plugins does not change the side', async (_n, openIt, closeIt) => {
    const { rerender, p } = await ready()
    openIt()
    expect(segment('Plugins')).toBeDisabled()
    toPlugins()
    expect(stub()).toBeNull()
    rerender(<LibraryDialog {...p} {...request('plugins', 1)} />)
    expect(stub()).toBeNull()
    closeIt()
    // The refused request is not replayed once the overlay is gone.
    expect(stub()).toBeNull()
    expect(segment('Plugins')).toBeEnabled()
  })

  it('while Add a source is open', async () => {
    const env = makeEnv()
    const sources: SourcesBinding = { sources: env.sources, available: () => true, subscribe: () => () => {} }
    const { rerender, p } = await ready({ sources })
    fireEvent.click(await screen.findByTestId('library-add-source'))
    expect(segment('Plugins')).toBeDisabled()
    rerender(<LibraryDialog {...p} {...request('plugins', 1)} />)
    expect(stub()).toBeNull()
  })
})

describe('an armed delete confirmation and closing the dialog', () => {
  beforeEach((ctx) => requiresPreview(ctx, 'plugins'))

  const closers: [string, () => void][] = [
    ['the close button', () => fireEvent.click(screen.getByRole('button', { name: 'Close' }))],
    ['the backdrop', () => fireEvent.click(document.querySelector('.hwlib-overlay')!)],
  ]

  async function armThenClose(close: () => void) {
    const view = await ready()
    fireEvent.click(screen.getByRole('button', { name: /delete from library/i }))
    expect(segment('Plugins')).toBeDisabled()
    close()
    expect(view.p.onClose).toHaveBeenCalledTimes(1)
    view.rerender(<LibraryDialog {...view.p} open={false} />)
    return view
  }

  it.each(closers)('a later request for Plugins is applied after %s', async (_n, close) => {
    const { rerender, p } = await armThenClose(close)
    rerender(<LibraryDialog {...p} {...request('plugins', 1)} open />)
    expect(await screen.findByTestId('stub-side')).toBeInTheDocument()
    expect(segment('Plugins')).toHaveAttribute('aria-pressed', 'true')
  })

  it.each(closers)('the switch works on reopening after %s', async (_n, close) => {
    const { rerender, p } = await armThenClose(close)
    rerender(<LibraryDialog {...p} open />)
    await screen.findByRole('listbox')
    expect(segment('Plugins')).toBeEnabled()
    toPlugins()
    expect(stub()).toBeInTheDocument()
  })
})

describe('keys on the Plugins side', () => {
  beforeEach((ctx) => requiresPreview(ctx, 'plugins'))

  it('runs none of the Library’s actions', async () => {
    const { p } = await ready()
    ;(document.activeElement as HTMLElement).blur()
    // The control: on Library these keys act.
    const first = selected()
    fireEvent.keyDown(document.body, { key: 'ArrowRight' })
    expect(selected()).not.toBe(first)
    fireEvent.keyDown(document.body, { key: 'Enter' })
    expect(p.onInsert).toHaveBeenCalled()
    vi.mocked(p.onInsert).mockClear()
    vi.mocked(p.onOpenAsDocument).mockClear()
    const before = selected()

    toPlugins()
    ;(document.activeElement as HTMLElement).blur()
    for (const key of ['ArrowRight', 'ArrowLeft', 'ArrowDown', 'ArrowUp', 'Enter']) fireEvent.keyDown(document.body, { key })
    fireEvent.keyDown(document.body, { key: 'ArrowRight' })
    fireEvent.keyDown(document.body, { key: 'Enter', metaKey: true })
    fireEvent.keyDown(document.body, { key: 'Enter', ctrlKey: true })
    await act(async () => {})
    expect(p.onInsert).not.toHaveBeenCalled()
    expect(p.onOpenAsDocument).not.toHaveBeenCalled()
    toLibrary()
    expect(selected()).toBe(before)
  })

  it.each(['modal', 'window'] as const)('Escape closes when nothing on the side claims it (%s)', async (variant) => {
    const { p } = await ready({ variant })
    toPlugins()
    fireEvent.keyDown(searchBox(), { key: 'Escape' })
    expect(p.onClose).toHaveBeenCalledTimes(1)
  })

  it('Escape claimed by the side (preventDefault) does not close', async () => {
    const { p } = await ready()
    toPlugins()
    seam.claimEscape = true
    fireEvent.keyDown(searchBox(), { key: 'Escape' })
    fireEvent.keyDown(document.body, { key: 'Escape' })
    expect(p.onClose).not.toHaveBeenCalled()
    seam.claimEscape = false
    fireEvent.keyDown(document.body, { key: 'Escape' })
    expect(p.onClose).toHaveBeenCalledTimes(1)
  })
})

describe('Escape on the Library side, claimed by an earlier listener', () => {
  /** Added before the dialog's own, so it runs first: the Welcome screen under
   *  the web Library is one. */
  const claim = (e: KeyboardEvent) => {
    if (e.key === 'Escape') e.preventDefault()
  }
  beforeEach(() => document.addEventListener('keydown', claim))
  afterEach(() => document.removeEventListener('keydown', claim))

  async function escapeCloses(over: Partial<LibraryDialogProps>) {
    const { p } = await ready(over)
    fireEvent.keyDown(document.body, { key: 'Escape' })
    expect(p.onClose).toHaveBeenCalledTimes(1)
  }

  it.each(['modal', 'window'] as const)('still closes the dialog with the Plugins feature off (%s)', async (variant) => {
    seam.on = false
    await escapeCloses({ variant })
  })

  it.for(['modal', 'window'] as const)('still closes the dialog on Library with the feature on, also after Plugins (%s)', async (variant, ctx) => {
    requiresPreview(ctx, 'plugins')
    const { p } = await ready({ variant })
    fireEvent.keyDown(document.body, { key: 'Escape' })
    expect(p.onClose).toHaveBeenCalledTimes(1)
    toPlugins()
    fireEvent.keyDown(document.body, { key: 'Escape' })
    // Only the Plugins side yields.
    expect(p.onClose).toHaveBeenCalledTimes(1)
    toLibrary()
    fireEvent.keyDown(document.body, { key: 'Escape' })
    expect(p.onClose).toHaveBeenCalledTimes(2)
  })
})

describe('the column widths on the Plugins side', () => {
  beforeEach((ctx) => requiresPreview(ctx, 'plugins'))

  it('are the Library’s stored widths, and resizing them changes both sides', async () => {
    persistColWidths({ sidebar: 200, detail: 260 })
    await ready()
    toPlugins()
    expect(sideProps().colWidths).toEqual({ sidebar: 200, detail: 260 })

    act(() => pointer(screen.getByTestId('stub-resize-sidebar'), 'pointerdown', 100))
    act(() => pointer(window, 'pointermove', 140))
    act(() => pointer(window, 'pointerup', 140))
    expect(sideProps().colWidths.sidebar).toBe(240)
    // The detail divider is on the pane's left edge: rightward narrows it.
    act(() => pointer(screen.getByTestId('stub-resize-detail'), 'pointerdown', 300))
    act(() => pointer(window, 'pointermove', 280))
    act(() => pointer(window, 'pointerup', 280))
    expect(sideProps().colWidths.detail).toBe(280)
    expect(loadColWidths()).toEqual({ sidebar: 240, detail: 280 })

    toLibrary()
    expect((document.querySelector('.hwlib__sidebar') as HTMLElement).style.width).toBe('240px')
    expect((document.querySelector('.hwlib__detail') as HTMLElement).style.width).toBe('280px')
  })
})
