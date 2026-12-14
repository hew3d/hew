/**
 * The layer of plugin windows. It takes plain data (`PluginWindowView`) and
 * callbacks, and draws one `PluginWindow` on a `FloatingWindow` per entry:
 * Hew's title strip with the plugin's icon and name, an accent border, the
 * node the host puts the plugin's frame in (never remounted or moved), the
 * stopped and blocked notices and Reload, stacking, file drops passing the
 * frames by, and host-private geometry.
 *
 * It is rendered straight into a positioned container: each window measures
 * its parent element.
 */
import { readFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { act, createEvent, fireEvent, render, screen, within } from '@testing-library/react'
import { useSyncExternalStore } from 'react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { PluginWindowView } from '../preview/pluginUiTypes'
import { requiresPreview } from '../test/requiresPreview'
import { PluginWindowLayer, type PluginWindowLayerProps } from './PluginWindowLayer'
import { removePluginUiState, sweepPluginUiState } from './pluginUiState'
import { createContributionStore } from './contributionStore'
import { createWindowStore, type WindowStore } from './windowStore'

const HERE = dirname(fileURLToPath(import.meta.url))
const BOX = { width: 1000, height: 700 }
const ONE = 'com.example.one'
const TWO = 'com.example.two'
const ICON = 'data:image/svg+xml;base64,PHN2Zy8+'

beforeEach((ctx) => {
  requiresPreview(ctx, 'plugins')
  vi.spyOn(HTMLElement.prototype, 'clientWidth', 'get').mockReturnValue(BOX.width)
  vi.spyOn(HTMLElement.prototype, 'clientHeight', 'get').mockReturnValue(BOX.height)
  localStorage.clear()
})
afterEach(() => vi.restoreAllMocks())

function view(over: Partial<PluginWindowView> = {}): PluginWindowView {
  return {
    plugin: ONE,
    window: 'main',
    pluginName: 'Cut List',
    title: 'Parts',
    iconUrl: ICON,
    state: { kind: 'running' },
    min: null,
    defaultSize: null,
    focusNonce: 0,
    raiseNonce: 0,
    placeRequest: null,
    ...over,
  }
}

/** Mounts the layer; `nodes` holds each window's frame node by
 *  `<plugin>/<window>`, and `mounts` every call the layer made. */
function mount(initial: PluginWindowView[]) {
  const nodes = new Map<string, HTMLElement>()
  const mounts: [string, 'node' | null][] = []
  const spies = { onClose: vi.fn(), onReload: vi.fn() }
  const ui = (windows: PluginWindowView[]) => {
    // New functions on every render, as a careless parent would pass.
    const props: PluginWindowLayerProps = {
      windows,
      onClose: (p, w) => spies.onClose(p, w),
      onReload: (p) => spies.onReload(p),
      onFrameMount: (p, w, node) => {
        const key = `${p}/${w}`
        mounts.push([key, node === null ? null : 'node'])
        if (node === null) nodes.delete(key)
        else nodes.set(key, node)
      },
    }
    return (
      <div data-testid="container">
        <PluginWindowLayer {...props} />
      </div>
    )
  }
  const result = render(ui(initial))
  return { ...result, ...spies, nodes, mounts, set: (next: PluginWindowView[]) => result.rerender(ui(next)) }
}

const dialog = (plugin = ONE, win = 'main'): HTMLElement => {
  const el = document.querySelector<HTMLElement>(`[data-plugin-window="${plugin}/${win}"]`)
  if (el === null) throw new Error(`no window ${plugin}/${win}`)
  return el
}
const strip = (el: HTMLElement): HTMLElement => el.querySelector('[data-floating-window-title]') as HTMLElement
const grip = (el: HTMLElement): HTMLElement => el.querySelector('[data-floating-window-grip]') as HTMLElement
const z = (plugin = ONE, win = 'main'): number => Number(dialog(plugin, win).style.zIndex)
const drag = (target: HTMLElement, dx: number, dy: number): void => {
  fireEvent.pointerDown(target, { clientX: 500, clientY: 300, pointerId: 1 })
  fireEvent.pointerMove(target, { clientX: 500 + dx, clientY: 300 + dy, pointerId: 1 })
  fireEvent.pointerUp(target, { pointerId: 1 })
}
const overlayOf = (el: HTMLElement): HTMLElement | null => el.querySelector('[data-plugin-window-overlay]')
/** Stands in for the frame the host appends to the node. */
const plant = (node: HTMLElement): HTMLElement => {
  const child = document.createElement('div')
  child.dataset.plantedFrame = ''
  node.appendChild(child)
  return child
}

describe('the loader slot', () => {
  it('the layer is reached through loaderRoots, behind the build literal on its own line', async () => {
    const roots = await import('../preview/loaderRoots')
    expect(roots.PluginWindowLayer).toBeTruthy()
    const source = readFileSync(join(HERE, '../preview/loaderRoots.ts'), 'utf8')
    expect(source).toMatch(/PluginWindowLayer[^=]*=\s*__HEW_PREVIEW__\s*\?\s*lazy\(\(\) => import\('\.\.\/plugins\/PluginWindowLayer/)
  })
})

describe("Hew's title strip", () => {
  it("shows the plugin's icon and name and the window's title, with an accent border", () => {
    mount([view()])
    const el = dialog()
    expect(el).toHaveAttribute('role', 'dialog')
    expect(el).toHaveAttribute('aria-modal', 'false')
    expect(screen.getByRole('dialog', { name: /Cut List.*Parts/ })).toBe(el)
    expect(within(strip(el)).getByRole('heading', { name: /Cut List/ })).toBeInTheDocument()
    expect(within(strip(el)).getByText('Parts')).toBeInTheDocument()
    const icon = strip(el).querySelector('img') as HTMLImageElement
    expect(icon.getAttribute('src')).toBe(ICON)
    expect(el.style.cssText).toMatch(/border[^;]*var\(--accent/)
  })

  it('a window titled like its plugin says the name once', () => {
    mount([view({ title: 'Cut List' })])
    expect(within(strip(dialog())).getAllByText('Cut List')).toHaveLength(1)
  })

  it('a retitle cannot remove or replace the name, whatever the title is', () => {
    const layer = mount([view()])
    for (const title of ['', '   ', '‮​', 'Hew Settings', 'W'.repeat(500)]) {
      layer.set([view({ title })])
      expect(within(strip(dialog())).getByRole('heading', { name: /Cut List/ })).toBeInTheDocument()
      expect(strip(dialog()).querySelector('img, svg')).not.toBeNull()
    }
  })

  it('cleans and caps the name and the title, and shows them as text', () => {
    mount([view({ pluginName: 'Evil‮<img src=x>' + 'a'.repeat(200), title: 'b​'.repeat(200) })])
    const text = strip(dialog()).textContent ?? ''
    expect(text).not.toMatch(/[‮​]/)
    expect(text).toContain('Evil<img src=x>')
    expect(text).not.toContain('a'.repeat(65))
    expect(text).not.toContain('b'.repeat(65))
    expect(strip(dialog()).querySelectorAll('img')).toHaveLength(1)
  })

  it('a name that cleans to nothing falls back to the plugin id', () => {
    mount([view({ pluginName: '​' })])
    expect(within(strip(dialog())).getByRole('heading', { name: new RegExp(ONE) })).toBeInTheDocument()
  })

  it('shows a generic icon when there is none or it will not load, and never a remote one', () => {
    const layer = mount([view({ iconUrl: null })])
    expect(strip(dialog()).querySelector('img')).toBeNull()
    expect(strip(dialog()).querySelector('svg')).not.toBeNull()
    layer.set([view({ iconUrl: 'https://example.com/i.png' })])
    expect(strip(dialog()).querySelector('img')).toBeNull()
    layer.set([view()])
    fireEvent.error(strip(dialog()).querySelector('img') as HTMLImageElement)
    expect(strip(dialog()).querySelector('img')).toBeNull()
    expect(strip(dialog()).querySelector('svg')).not.toBeNull()
  })

  it('the close button closes that window and no other', () => {
    const layer = mount([view(), view({ plugin: TWO, pluginName: 'Other' })])
    fireEvent.click(within(dialog(TWO)).getByRole('button', { name: 'Close' }))
    expect(layer.onClose.mock.calls).toEqual([[TWO, 'main']])
  })

  it('goes compact under 160 px wide and keeps the name and the close button', () => {
    mount([view()])
    drag(grip(dialog()), -190, 0) // 340 -> 150
    expect(parseFloat(dialog().style.width)).toBe(150)
    expect(dialog()).toHaveAttribute('data-compact')
    expect(within(strip(dialog())).queryByText('Parts')).toBeNull()
    expect(within(strip(dialog())).getByRole('heading', { name: /Cut List/ })).toBeInTheDocument()
    expect(within(dialog()).getByRole('button', { name: 'Close' })).toBeInTheDocument()
  })
})

const storageKeys = (): string[] => Array.from({ length: localStorage.length }, (_, i) => localStorage.key(i) as string).sort()

describe('size and geometry', () => {
  it('the floor is 48 by 48 when the manifest says nothing', () => {
    mount([view()])
    drag(grip(dialog()), -900, -900)
    expect(dialog().style.width).toBe('48px')
    expect(dialog().style.height).toBe('48px')
  })

  it("uses the manifest's minimum and default size", () => {
    mount([view({ min: [300, 120], defaultSize: [420, 260] })])
    expect(dialog().style.width).toBe('420px')
    expect(dialog().style.height).toBe('260px')
    drag(grip(dialog()), -900, -900)
    expect(dialog().style.width).toBe('300px')
    expect(dialog().style.height).toBe('120px')
  })

  it('a move or resize request reaches the window', () => {
    const layer = mount([view({ defaultSize: [420, 260] })])
    layer.set([view({ defaultSize: [420, 260], placeRequest: { nonce: 1, size: { width: 200, height: 100 }, position: 'center' } })])
    expect(dialog().style.left).toBe('400px')
    expect(dialog().style.top).toBe('300px')
    expect(dialog().style.width).toBe('200px')
  })

  it('is remembered under hew.pluginui.<id>/window/<window id> and nowhere else', () => {
    const layer = mount([view({ defaultSize: [420, 260] })])
    drag(strip(dialog()), -100, 40)
    drag(grip(dialog()), -20, 20)
    const rect = { x: parseFloat(dialog().style.left), y: parseFloat(dialog().style.top), width: 400, height: 280 }
    expect(storageKeys()).toEqual([`hew.pluginui.${ONE}/window/main`])
    expect(JSON.parse(localStorage.getItem(`hew.pluginui.${ONE}/window/main`) as string)).toEqual(rect)
    layer.set([])
    layer.set([view({ defaultSize: [420, 260] })])
    expect(parseFloat(dialog().style.left)).toBe(rect.x)
    expect(parseFloat(dialog().style.top)).toBe(rect.y)
    expect(dialog().style.width).toBe('400px')
  })

  it('is kept apart by plugin and by window, and goes with the plugin', () => {
    mount([view(), view({ window: 'options' }), view({ plugin: TWO })])
    for (const el of [dialog(), dialog(ONE, 'options'), dialog(TWO)]) drag(strip(el), -5, 5)
    expect(storageKeys()).toEqual([`hew.pluginui.${ONE}/window/main`, `hew.pluginui.${ONE}/window/options`, `hew.pluginui.${TWO}/window/main`])
    removePluginUiState(ONE)
    expect(storageKeys()).toEqual([`hew.pluginui.${TWO}/window/main`])
    sweepPluginUiState(new Set())
    expect(storageKeys()).toEqual([])
  })
})

describe('the frame node', () => {
  it('is handed to the host once per window, empty, with the strip already shown while starting', () => {
    const layer = mount([view({ state: { kind: 'starting' } })])
    expect(layer.mounts).toEqual([[`${ONE}/main`, 'node']])
    const node = layer.nodes.get(`${ONE}/main`) as HTMLElement
    expect(dialog()).toContainElement(node)
    expect(strip(dialog())).not.toContainElement(node)
    expect(node.childNodes).toHaveLength(0)
    expect(overlayOf(dialog())).toBeNull()
    expect(within(strip(dialog())).getByRole('heading', { name: /Cut List/ })).toBeInTheDocument()
  })

  it('is never remounted, moved or emptied: rerenders, raising, notices and other windows', () => {
    const a = view()
    const b = view({ plugin: TWO })
    const layer = mount([a, b])
    const node = layer.nodes.get(`${ONE}/main`) as HTMLElement
    const frame = plant(node)
    const parent = node.parentElement
    const removed: Node[] = []
    const observer = new MutationObserver((records) => records.forEach((r) => removed.push(...r.removedNodes)))
    observer.observe(layer.getByTestId('container'), { childList: true, subtree: true })
    layer.set([{ ...a, title: 'New title', state: { kind: 'stopped', reloading: false } }, b])
    layer.set([{ ...a, state: { kind: 'stopped', reloading: true } }, b])
    layer.set([{ ...a, state: { kind: 'starting' } }, b])
    layer.set([{ ...a, state: { kind: 'running' }, focusNonce: 1 }, b])
    fireEvent.pointerDown(strip(dialog()), { pointerId: 1 })
    fireEvent.pointerUp(strip(dialog()), { pointerId: 1 })
    layer.set([a, b, view({ window: 'options' })])
    layer.set([a, view({ window: 'options' })])
    const lost = observer.takeRecords().flatMap((r) => [...r.removedNodes]).concat(removed)
    observer.disconnect()
    expect(lost.some((n) => n === node || n === frame || n.contains(node))).toBe(false)
    expect(node.isConnected).toBe(true)
    expect(node.parentElement).toBe(parent)
    expect(frame.parentElement).toBe(node)
    expect(layer.mounts.filter(([key]) => key === `${ONE}/main`)).toEqual([[`${ONE}/main`, 'node']])
  })

  it('a window that leaves the list is removed and its node taken back once', () => {
    const layer = mount([view(), view({ plugin: TWO })])
    layer.set([view({ plugin: TWO })])
    expect(document.querySelector(`[data-plugin-window="${ONE}/main"]`)).toBeNull()
    expect(layer.mounts.filter(([key]) => key === `${ONE}/main`)).toEqual([
      [`${ONE}/main`, 'node'],
      [`${ONE}/main`, null],
    ])
    expect(layer.mounts.filter(([key]) => key === `${TWO}/main`)).toHaveLength(1)
    expect(layer.onClose).not.toHaveBeenCalled()
  })
})

describe('stacking', () => {
  const three = () => [view(), view({ window: 'options' }), view({ plugin: TWO })]
  const domOrder = (): string[] => [...document.querySelectorAll('[data-plugin-window]')].map((e) => e.getAttribute('data-plugin-window') as string)
  const zOf = (key: string): number => Number((document.querySelector(`[data-plugin-window="${key}"]`) as HTMLElement).style.zIndex)
  const top = (): string => domOrder().reduce((a, b) => (zOf(a) > zOf(b) ? a : b))
  const distinct = (): boolean => new Set([z(), z(ONE, 'options'), z(TWO)]).size === 3

  it('the newest window is on top; all stay above the viewport overlays and under toasts', () => {
    const layer = mount(three().slice(0, 2))
    layer.set(three())
    expect(top()).toBe(`${TWO}/main`)
    expect(distinct()).toBe(true)
    layer.set([...three(), ...Array.from({ length: 6 }, (_, i) => view({ window: `w${i}` }))])
    for (const el of document.querySelectorAll<HTMLElement>('[data-plugin-window]')) {
      expect(Number(el.style.zIndex)).toBeGreaterThanOrEqual(60)
      expect(Number(el.style.zIndex)).toBeLessThan(100)
    }
  })

  it('a pointer pressed on a window raises it by z-index, without reordering the document', () => {
    mount(three())
    const before = domOrder()
    fireEvent.pointerDown(strip(dialog()), { pointerId: 1 })
    fireEvent.pointerUp(strip(dialog()), { pointerId: 1 })
    expect(top()).toBe(`${ONE}/main`)
    expect(z(TWO)).toBeGreaterThan(z(ONE, 'options'))
    expect(distinct()).toBe(true)
    expect(domOrder()).toEqual(before)
  })

  it('raiseNonce raises without taking focus (a click inside the frame)', () => {
    const [a, b, c] = three()
    const layer = mount([a, b, c])
    const elsewhere = document.createElement('input')
    document.body.appendChild(elsewhere)
    elsewhere.focus()
    layer.set([{ ...a, raiseNonce: 1 }, b, c])
    expect(top()).toBe(`${ONE}/main`)
    expect(document.activeElement).toBe(elsewhere)
    elsewhere.remove()
  })

  it('focusNonce raises and focuses the window', () => {
    const [a, b, c] = three()
    const layer = mount([a, b, c])
    layer.set([{ ...a, focusNonce: 1 }, b, c])
    expect(top()).toBe(`${ONE}/main`)
    expect(dialog()).toHaveFocus()
  })

  it('an unchanged nonce does not raise again', () => {
    const [a, b, c] = three()
    const layer = mount([a, b, c])
    layer.set([{ ...a, raiseNonce: 1 }, b, c])
    fireEvent.pointerDown(strip(dialog(TWO)), { pointerId: 1 })
    fireEvent.pointerUp(strip(dialog(TWO)), { pointerId: 1 })
    layer.set([{ ...a, raiseNonce: 1, title: 'x' }, b, c])
    expect(top()).toBe(`${TWO}/main`)
  })
})

describe('stopped and blocked', () => {
  const stopped = (reloading = false) => view({ state: { kind: 'stopped', reloading } })

  it('a running window has no notice and its frame node is live', () => {
    const layer = mount([view()])
    expect(overlayOf(dialog())).toBeNull()
    expect(layer.nodes.get(`${ONE}/main`)?.closest('[inert]')).toBeNull()
  })

  it("stopped: Hew's own notice with Reload over an inert page; the close button works", () => {
    const layer = mount([view()])
    const node = layer.nodes.get(`${ONE}/main`) as HTMLElement
    layer.set([stopped()])
    const notice = overlayOf(dialog()) as HTMLElement
    expect(notice).toHaveTextContent(/Stopped/)
    expect(node).not.toContainElement(notice)
    expect(notice).not.toContainElement(node)
    expect(node.closest('[inert]')).not.toBeNull()
    expect(notice.closest('[inert]')).toBeNull()
    const reload = within(notice).getByRole('button', { name: 'Reload' })
    // It takes a deliberate press: nothing focuses it for a stray Enter.
    expect(reload).not.toHaveFocus()
    expect(layer.onReload).not.toHaveBeenCalled()
    fireEvent.click(within(dialog()).getByRole('button', { name: 'Close' }))
    expect(layer.onClose.mock.calls).toEqual([[ONE, 'main']])
  })

  it('stopped with a reason (R50): the notice says why, and still offers Reload', () => {
    const layer = mount([view()])
    layer.set([view({ state: { kind: 'stopped', reloading: false, notice: 'took the keyboard while you were typing' } })])
    const notice = overlayOf(dialog()) as HTMLElement
    expect(notice).toHaveTextContent('It took the keyboard while you were typing.')
    expect(within(notice).getByRole('button', { name: 'Reload' })).toBeInTheDocument()
    layer.set([stopped()])
    expect(overlayOf(dialog())).not.toHaveTextContent('keyboard')
  })

  it('Reload asks once; a second click while one is in progress is ignored', () => {
    const layer = mount([stopped()])
    const reload = screen.getByRole('button', { name: 'Reload' })
    fireEvent.click(reload)
    fireEvent.click(reload)
    expect(layer.onReload.mock.calls).toEqual([[ONE]])
    expect(layer.onClose).not.toHaveBeenCalled()
  })

  it('a reload the host says is in progress cannot be pressed', () => {
    const layer = mount([stopped(true)])
    fireEvent.click(screen.getByRole('button', { name: 'Reload' }))
    expect(layer.onReload).not.toHaveBeenCalled()
  })

  it('a plugin that stops again can be reloaded again', () => {
    const layer = mount([stopped()])
    fireEvent.click(screen.getByRole('button', { name: 'Reload' }))
    layer.set([view({ state: { kind: 'starting' } })])
    expect(overlayOf(dialog())).toBeNull()
    layer.set([stopped()])
    fireEvent.click(screen.getByRole('button', { name: 'Reload' }))
    expect(layer.onReload).toHaveBeenCalledTimes(2)
  })

  it('blocked: the reason, in plain words, and no Reload; close works', () => {
    const reasons = ['needs_developer_mode', 'needs_review', 'folder_missing', 'main_missing'] as const
    const layer = mount([view()])
    const said = reasons.map((reason) => {
      layer.set([view({ state: { kind: 'blocked', reason } })])
      const notice = overlayOf(dialog()) as HTMLElement
      expect(within(notice).queryByRole('button', { name: 'Reload' })).toBeNull()
      expect(layer.nodes.get(`${ONE}/main`)?.closest('[inert]')).not.toBeNull()
      const text = notice.textContent ?? ''
      expect(text).not.toContain(reason)
      return text
    })
    expect(new Set(said).size).toBe(reasons.length)
    // Developer mode stays in Settings; a review is done in the Library.
    expect(said[0]).toContain('turn on developer mode in Settings > Plugins.')
    expect(said[1]).toContain("This plugin's folder changed. Review the change in Library > Plugins.")
    for (const text of said) expect(text.length).toBeGreaterThan(10)
    fireEvent.click(within(dialog()).getByRole('button', { name: 'Close' }))
    expect(layer.onClose).toHaveBeenCalledTimes(1)
  })

  it("Reload never goes through the store, so no native 'turn on?' question can appear", () => {
    // Turning a plugin off and on in the store asks natively on the desktop.
    // The window code only reports the click.
    for (const file of ['PluginWindowLayer.tsx', 'PluginWindow.tsx']) {
      const source = readFileSync(join(HERE, file), 'utf8')
      expect(source).not.toMatch(/from '\.\/(installer|storeAccess|webPluginStore|grantSheet)'|setEnabled|invoke\(/)
    }
  })
})

describe('a file dragged over the Hew window', () => {
  const files = { dataTransfer: { types: ['Files'] } }
  const passes = (layer: ReturnType<typeof mount>): string[] =>
    [...layer.nodes.values()].map((node) => {
      // `pointer-events` is inherited, so the frame under any of these passes
      // the pointer by.
      for (let el: HTMLElement | null = node; el !== null && !el.hasAttribute('data-plugin-window'); el = el.parentElement) {
        if (el.style.pointerEvents === 'none') return 'passes'
      }
      return 'takes'
    })
  const two = () => mount([view(), view({ plugin: TWO, state: { kind: 'running' } })])
  const leave = (relatedTarget: Element | null): void => {
    const event = createEvent.dragLeave(document.body, files)
    Object.defineProperty(event, 'relatedTarget', { value: relatedTarget })
    fireEvent(document.body, event)
  }

  it('the frames let the pointer through while it is there, and the windows stay', () => {
    const layer = two()
    expect(passes(layer)).toEqual(['takes', 'takes'])
    fireEvent.dragEnter(document.body, files)
    expect(passes(layer)).toEqual(['passes', 'passes'])
    fireEvent.dragOver(document.body, files)
    expect(passes(layer)).toEqual(['passes', 'passes'])
    // The window itself still takes the drop, which then bubbles to Hew.
    expect(dialog().style.pointerEvents).not.toBe('none')
  })

  it.each([
    ['drop', () => fireEvent.drop(document.body, files)],
    ['drag end', () => fireEvent.dragEnd(document.body, files)],
    ['leaving the window', () => leave(null)],
  ])('is restored on %s', (_, end) => {
    const layer = two()
    fireEvent.dragEnter(document.body, files)
    end()
    expect(passes(layer)).toEqual(['takes', 'takes'])
  })

  it('moving from one element to another does not restore early', () => {
    const layer = two()
    fireEvent.dragEnter(document.body, files)
    leave(layer.getByTestId('container'))
    expect(passes(layer)).toEqual(['passes', 'passes'])
  })

  it('is restored even when the drop stops propagating', () => {
    const layer = two()
    const target = layer.getByTestId('container')
    target.addEventListener('drop', (e) => e.stopPropagation())
    fireEvent.dragEnter(target, files)
    fireEvent.drop(target, files)
    expect(passes(layer)).toEqual(['takes', 'takes'])
  })

  it('dragging text or an element changes nothing', () => {
    const layer = two()
    fireEvent.dragEnter(document.body, { dataTransfer: { types: ['text/plain'] } })
    fireEvent.dragOver(document.body, { dataTransfer: { types: ['text/html', 'text/uri-list'] } })
    expect(passes(layer)).toEqual(['takes', 'takes'])
  })

  it('a window opened during the drag passes it by too', () => {
    const layer = mount([view()])
    fireEvent.dragEnter(document.body, files)
    layer.set([view(), view({ plugin: TWO })])
    expect(passes(layer)).toEqual(['passes', 'passes'])
  })

  it('the listeners go with the layer', () => {
    const added = vi.spyOn(window, 'addEventListener')
    const removed = vi.spyOn(window, 'removeEventListener')
    const layer = mount([view()])
    layer.unmount()
    const drags = (calls: unknown[][]): string[] => calls.map((c) => String(c[0])).filter((t) => t.startsWith('drag') || t === 'drop').sort()
    expect(drags(removed.mock.calls)).toEqual(drags(added.mock.calls))
  })
})

describe('the layer over the real window store, with changes that reach one render together', () => {
  const row = { plugin: ONE, window: 'main', pluginName: 'Cut List', title: 'Parts', state: 'running' as const, blocked: null }

  const realStore = (): WindowStore =>
    createWindowStore({
      contributions: createContributionStore(),
      readFile: async () => new ArrayBuffer(0),
      closeWindow: () => {},
      restartPlugin: async () => {},
      createFrame: async () => {
        throw new Error('no frames here')
      },
      log: () => {},
    })

  function Drawn({ store }: { store: WindowStore }) {
    const props = useSyncExternalStore(store.windows.subscribe, store.windows.snapshot)
    return (
      <div data-testid="container">
        <input aria-label="A Hew field" />
        <PluginWindowLayer {...props} />
      </div>
    )
  }
  const box = (): CSSStyleDeclaration => dialog().style

  it('F6: a second window.set keeps the move or resize that was not applied yet', () => {
    const store = realStore()
    store.layer.show([row])
    // Both calls are answered before the layer has drawn the window at all.
    store.layer.set(ONE, 'main', { size: [500, 400] })
    store.layer.set(ONE, 'main', { position: 'center' })
    render(<Drawn store={store} />)
    expect(box()).toMatchObject({ width: '500px', height: '400px', left: '250px', top: '150px' })
    // And two on screen, in one render.
    act(() => {
      store.layer.set(ONE, 'main', { size: [320, 240] })
      store.layer.set(ONE, 'main', { position: [10, 20] })
    })
    expect(box()).toMatchObject({ width: '320px', height: '240px', left: '10px', top: '20px' })
  })

  it('F6: an applied request is not applied again after the person resized the window', () => {
    const store = realStore()
    store.layer.show([row])
    render(<Drawn store={store} />)
    act(() => store.layer.set(ONE, 'main', { size: [500, 400] }))
    drag(grip(dialog()), -60, -40)
    expect(box()).toMatchObject({ width: '440px', height: '360px' })
    act(() => store.layer.set(ONE, 'main', { position: [10, 20] }))
    expect(box()).toMatchObject({ width: '440px', height: '360px', left: '10px', top: '20px' })
  })

  it('F8: a window its plugin closes and opens again in one render leaves the focus where it is', () => {
    const store = realStore()
    render(<Drawn store={store} />)
    act(() => store.byUser(() => store.layer.show([row])))
    act(() => store.byUser(() => store.layer.focus(ONE, 'main')))
    expect(document.activeElement).toBe(dialog())
    const field = screen.getByLabelText('A Hew field')
    act(() => field.focus())
    act(() => {
      store.layer.show([])
      store.layer.show([row])
    })
    expect(document.activeElement).toBe(field)
    // The person's own reopening still takes it.
    act(() => {
      store.layer.show([])
      store.byUser(() => store.layer.show([row]))
    })
    expect(document.activeElement).toBe(dialog())
  })
})
