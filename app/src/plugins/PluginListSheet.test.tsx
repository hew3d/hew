/* oxlint-disable lingui/no-unlocalized-strings -- test data */
/**
 * Render spec for the plugin list sheet (M5-PLAN D42, D43, D46, D47; work
 * package W7). The module is `app/src/plugins/PluginListSheet.tsx`, drawn on
 * `app/src/shop/Sheet.tsx`. It reads an `OpenSheet` (`sheetStore.ts`) and
 * owns no state but its rows' press timers.
 *
 * Props this spec fixes (the design names the component, not its props):
 *
 *   sheet: OpenSheet                          what to draw
 *   hiddenKeys: ReadonlySet<string>           Shop's `hiddenKeys` (nodeKey)
 *   orientation, containerRef, detent, onDetentChange, onHeightChange?
 *                                             passed to `Sheet` as PartsSheet's are
 *   onSelectRow(node: NodeRef)                tap on an entity row
 *   onLongPressRow(node: NodeRef)             long press on an entity row
 *   onToggleNode(node: NodeRef)               the eye
 *   onPlainRow(rowId: string)                 tap on a plain row (the host
 *                                             wires it to `store.rowTapped`)
 *   onClose()                                 the close button
 *
 * Where it is drawn:
 * - root `data-testid="plugin-sheet"`, handle `plugin-sheet-handle`;
 * - each row's root `data-testid="plugin-sheet-row-<row id>"`, dimmed
 *   (`opacity` 0.42, as a Parts row) when its node's `nodeKey` is in
 *   `hiddenKeys`;
 * - the close button's accessible name is "Close list";
 * - an eye is a button named "Hide <label>" or "Show <label>", as the Parts
 *   rows' are, on entity rows only (a row whose `node` is not null);
 * - a section's title is its own text element (uppercase is CSS, not text);
 * - the message of a pending, unavailable or stopped sheet, or of a ready
 *   sheet with no rows, is shown once, in an element with `role="status"`.
 */
import { act, fireEvent, render, screen, within } from '@testing-library/react'
import { createRef } from 'react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { requiresPreview } from '../test/requiresPreview'
import type { NodeRef } from '../panels/treeModel'
import { nodeKey } from '../panels/treeModel'
import { LONG_PRESS_MS } from '../shop/ShopApp'
import { PluginListSheet } from './PluginListSheet'
import type { OpenSheet } from './sheetStore'

const node = (id: bigint, kind: NodeRef['kind'] = 'object'): NodeRef => ({ kind, id })

const row = (id: string, over: Record<string, unknown> = {}) => ({ id, label: `Label ${id}`, detail: '', qty: null, node: null as NodeRef | null, ...over })

const READY: OpenSheet = {
  id: 'sheet:com.example.parts:list',
  title: 'Label list',
  pluginName: 'Part Labels',
  peek: '3 rows',
  state: 'ready',
  message: null,
  sections: [
    { id: 's1', title: 'Parts', rows: [row('r1', { label: 'Left side', detail: '400 mm', node: node(7n) }), row('r2', { label: 'Back', qty: 3, detail: '1 m', node: node(8n) })] },
    { id: 's2', title: 'Hardware', rows: [row('r3', { label: 'Tapped 2 times' })] },
  ],
}

function draw(sheet: OpenSheet = READY, over: Record<string, unknown> = {}) {
  const props = {
    sheet,
    hiddenKeys: new Set<string>(),
    orientation: 'portrait' as const,
    containerRef: createRef<HTMLDivElement>(),
    detent: 'half' as const,
    onDetentChange: vi.fn(),
    onHeightChange: vi.fn(),
    onSelectRow: vi.fn(),
    onLongPressRow: vi.fn(),
    onToggleNode: vi.fn(),
    onPlainRow: vi.fn(),
    onClose: vi.fn(),
    ...over,
  }
  const view = render(<PluginListSheet {...props} />)
  return { ...view, props }
}

const rowEl = (id: string) => screen.getByTestId(`plugin-sheet-row-${id}`)
const tap = (el: HTMLElement) => {
  fireEvent.pointerDown(el, { clientX: 10, clientY: 10 })
  fireEvent.pointerUp(el, { clientX: 10, clientY: 10 })
}

beforeEach((ctx) => requiresPreview(ctx, 'plugins'))
afterEach(() => vi.useRealTimers())

describe('the header (D44)', () => {
  it('shows the title, the plugin\'s name under it and the peek line', () => {
    draw()
    const root = screen.getByTestId('plugin-sheet')
    expect(within(root).getByText('Label list')).toBeInTheDocument()
    expect(within(root).getByText('Part Labels')).toBeInTheDocument()
    expect(within(root).getByText('3 rows')).toBeInTheDocument()
    const text = root.textContent ?? ''
    expect(text.indexOf('Label list')).toBeLessThan(text.indexOf('Part Labels'))
  })

  it('has a close button that calls onClose', () => {
    const { props } = draw()
    fireEvent.click(screen.getByRole('button', { name: 'Close list' }))
    expect(props.onClose).toHaveBeenCalledTimes(1)
  })

  it('closing is not also the start of a drag or a row tap', () => {
    const { props } = draw()
    const close = screen.getByRole('button', { name: 'Close list' })
    fireEvent.pointerDown(close, { clientX: 5, clientY: 5 })
    fireEvent.pointerUp(close, { clientX: 5, clientY: 5 })
    expect(props.onDetentChange).not.toHaveBeenCalled()
    expect(props.onSelectRow).not.toHaveBeenCalled()
  })

  it('shows hostile text as text', () => {
    const text = '<img src=x onerror=alert(1)>'
    const { container } = draw({ ...READY, title: text, pluginName: `${text}p`, peek: `${text}k`, sections: [{ id: 's', title: `${text}s`, rows: [row('r', { label: `${text}l`, detail: `${text}d` })] }] })
    expect(screen.getByText(text)).toBeInTheDocument()
    expect(container.querySelector('img[src="x"]')).toBeNull()
  })
})

describe('the frame (D43)', () => {
  it('is the shared Sheet: a root and a handle with its own test ids', () => {
    draw()
    expect(screen.getByTestId('plugin-sheet')).toBeInTheDocument()
    expect(screen.getByTestId('plugin-sheet-handle')).toBeInTheDocument()
    expect(screen.queryByTestId('parts-sheet')).toBeNull()
  })

  it('reports its height, and a half-open sheet is taller than the 64 px peek', () => {
    const { props } = draw(READY, { detent: 'half' })
    expect(props.onHeightChange).toHaveBeenCalled()
    expect(Math.max(...props.onHeightChange.mock.calls.map((c: number[]) => c[0]))).toBeGreaterThan(64)
  })

  it('at the peek detent it is 64 px', () => {
    draw(READY, { detent: 'peek' })
    expect(screen.getByTestId('plugin-sheet').style.height).toBe('64px')
  })

  it.each(['portrait', 'landscape'] as const)('draws in %s', (orientation) => {
    draw(READY, { orientation })
    expect(screen.getByText('Left side')).toBeInTheDocument()
  })
})

describe('the states (D42)', () => {
  it('pending: the header and one line, "Getting list…", no sections', () => {
    draw({ ...READY, state: 'pending', message: 'Getting list…', peek: '', sections: [] })
    expect(screen.getByText('Label list')).toBeInTheDocument()
    expect(screen.getByText('Part Labels')).toBeInTheDocument()
    expect(screen.getAllByRole('status').map((e) => e.textContent)).toEqual(['Getting list…'])
    expect(screen.queryByText('Parts')).toBeNull()
  })

  it.each(['unavailable', 'stopped'] as const)('%s: "<plugin> could not make this list", and close still works', (state) => {
    const { props } = draw({ ...READY, state, message: 'Part Labels could not make this list', peek: '', sections: [] })
    expect(screen.getAllByRole('status').map((e) => e.textContent)).toEqual(['Part Labels could not make this list'])
    fireEvent.click(screen.getByRole('button', { name: 'Close list' }))
    expect(props.onClose).toHaveBeenCalled()
  })

  it('ready with rows: the sections and rows, no status line', () => {
    draw()
    expect(screen.queryByRole('status')).toBeNull()
    expect(screen.getByText('Parts')).toBeInTheDocument()
    expect(screen.getByText('Hardware')).toBeInTheDocument()
  })

  it('ready with no rows: the message the store gives, once', () => {
    draw({ ...READY, message: 'Nothing to show', peek: '0 rows', sections: [] })
    expect(screen.getAllByRole('status').map((e) => e.textContent)).toEqual(['Nothing to show'])
  })

  it('draws a section with no rows as its title alone', () => {
    draw({ ...READY, sections: [{ id: 's', title: 'Empty one', rows: [] }] })
    expect(screen.getByText('Empty one')).toBeInTheDocument()
  })
})

describe('rows (D41, D46)', () => {
  it('draws the sections in order, each with its rows in order', () => {
    draw()
    const text = screen.getByTestId('plugin-sheet').textContent ?? ''
    const at = (s: string) => text.indexOf(s)
    expect([at('Parts'), at('Left side'), at('Back'), at('Hardware'), at('Tapped 2 times')].every((i) => i >= 0)).toBe(true)
    expect(at('Parts')).toBeLessThan(at('Left side'))
    expect(at('Left side')).toBeLessThan(at('Back'))
    expect(at('Back')).toBeLessThan(at('Hardware'))
    expect(at('Hardware')).toBeLessThan(at('Tapped 2 times'))
  })

  it('shows a row\'s detail, and "×n" before it when the qty is above 1', () => {
    draw()
    expect(rowEl('r1')).toHaveTextContent('400 mm')
    expect(rowEl('r1')).not.toHaveTextContent('×')
    const text = rowEl('r2').textContent ?? ''
    expect(text).toContain('×3')
    expect(text.indexOf('×3')).toBeLessThan(text.indexOf('1 m'))
  })

  it('draws a qty of 1 as nothing', () => {
    draw({ ...READY, sections: [{ id: 's', title: 'T', rows: [row('r', { qty: 1 })] }] })
    expect(rowEl('r')).not.toHaveTextContent('×')
  })

  it('an entity row has an eye; a plain row has none', () => {
    draw()
    expect(within(rowEl('r1')).getByRole('button', { name: 'Hide Left side' })).toBeInTheDocument()
    expect(within(rowEl('r2')).getByRole('button', { name: 'Hide Back' })).toBeInTheDocument()
    expect(within(rowEl('r3')).queryByRole('button')).toBeNull()
  })

  it('the eye follows hiddenKeys: "Show" and a dimmed row for a hidden part, and not for a visible one', () => {
    draw(READY, { hiddenKeys: new Set([nodeKey(node(7n))]) })
    expect(within(rowEl('r1')).getByRole('button', { name: 'Show Left side' })).toBeInTheDocument()
    expect(rowEl('r1').style.opacity).toBe('0.42')
    expect(within(rowEl('r2')).getByRole('button', { name: 'Hide Back' })).toBeInTheDocument()
    expect(rowEl('r2').style.opacity).not.toBe('0.42')
    expect(rowEl('r3').style.opacity).not.toBe('0.42')
  })

  it('a plain row is never dimmed, whatever is hidden', () => {
    draw(READY, { hiddenKeys: new Set([nodeKey(node(7n)), nodeKey(node(8n)), 'object:3']) })
    expect(rowEl('r3').style.opacity).not.toBe('0.42')
  })

  it('draws again when hiddenKeys changes', () => {
    const { rerender, props } = draw()
    expect(within(rowEl('r1')).getByRole('button', { name: 'Hide Left side' })).toBeInTheDocument()
    rerender(<PluginListSheet {...props} hiddenKeys={new Set([nodeKey(node(7n))])} />)
    expect(within(rowEl('r1')).getByRole('button', { name: 'Show Left side' })).toBeInTheDocument()
  })

  it('tells a group or instance row from an object row by the node\'s own key', () => {
    draw(
      { ...READY, sections: [{ id: 's', title: 'T', rows: [row('g', { label: 'A group', node: node(5n, 'group') }), row('o', { label: 'An object', node: node(5n) })] }] },
      { hiddenKeys: new Set([nodeKey(node(5n, 'group'))]) },
    )
    expect(within(rowEl('g')).getByRole('button', { name: 'Show A group' })).toBeInTheDocument()
    expect(within(rowEl('o')).getByRole('button', { name: 'Hide An object' })).toBeInTheDocument()
  })
})

describe('behavior of an entity row (D46)', () => {
  it('a tap selects it, as a Parts row does', () => {
    const { props } = draw()
    tap(rowEl('r1'))
    expect(props.onSelectRow).toHaveBeenCalledTimes(1)
    expect(props.onSelectRow).toHaveBeenCalledWith(node(7n))
    expect(props.onPlainRow).not.toHaveBeenCalled()
  })

  it('a long press isolates it and the release is not also a tap', () => {
    vi.useFakeTimers()
    const { props } = draw()
    fireEvent.pointerDown(rowEl('r1'), { clientX: 10, clientY: 10 })
    act(() => {
      vi.advanceTimersByTime(LONG_PRESS_MS)
    })
    expect(props.onLongPressRow).toHaveBeenCalledWith(node(7n))
    fireEvent.pointerUp(rowEl('r1'), { clientX: 10, clientY: 10 })
    expect(props.onSelectRow).not.toHaveBeenCalled()
  })

  it('moving past the slop before the time is up cancels the long press', () => {
    vi.useFakeTimers()
    const { props } = draw()
    fireEvent.pointerDown(rowEl('r1'), { clientX: 10, clientY: 10 })
    fireEvent.pointerMove(rowEl('r1'), { clientX: 10, clientY: 60 })
    act(() => {
      vi.advanceTimersByTime(LONG_PRESS_MS * 2)
    })
    expect(props.onLongPressRow).not.toHaveBeenCalled()
  })

  it('the eye toggles the node and is neither a tap nor the start of a long press', () => {
    vi.useFakeTimers()
    const { props } = draw()
    const eye = within(rowEl('r1')).getByRole('button', { name: 'Hide Left side' })
    fireEvent.pointerDown(eye, { clientX: 10, clientY: 10 })
    act(() => {
      vi.advanceTimersByTime(LONG_PRESS_MS * 2)
    })
    fireEvent.pointerUp(eye, { clientX: 10, clientY: 10 })
    fireEvent.click(eye)
    expect(props.onToggleNode).toHaveBeenCalledTimes(1)
    expect(props.onToggleNode).toHaveBeenCalledWith(node(7n))
    expect(props.onLongPressRow).not.toHaveBeenCalled()
    expect(props.onSelectRow).not.toHaveBeenCalled()
  })

  it('a row that unmounts with a press under way never fires it', () => {
    vi.useFakeTimers()
    const { props, rerender } = draw()
    fireEvent.pointerDown(rowEl('r1'), { clientX: 10, clientY: 10 })
    rerender(<PluginListSheet {...props} sheet={{ ...READY, state: 'unavailable', message: 'x', sections: [] }} />)
    act(() => {
      vi.advanceTimersByTime(LONG_PRESS_MS * 2)
    })
    expect(props.onLongPressRow).not.toHaveBeenCalled()
  })
})

describe('behavior of a plain row (D47)', () => {
  it('a tap calls onPlainRow with the row\'s id, and selects nothing', () => {
    const { props } = draw()
    tap(rowEl('r3'))
    expect(props.onPlainRow).toHaveBeenCalledTimes(1)
    expect(props.onPlainRow).toHaveBeenCalledWith('r3')
    expect(props.onSelectRow).not.toHaveBeenCalled()
  })

  it('a long press does not isolate anything', () => {
    vi.useFakeTimers()
    const { props } = draw()
    fireEvent.pointerDown(rowEl('r3'), { clientX: 10, clientY: 10 })
    act(() => {
      vi.advanceTimersByTime(LONG_PRESS_MS * 2)
    })
    fireEvent.pointerUp(rowEl('r3'), { clientX: 10, clientY: 10 })
    expect(props.onLongPressRow).not.toHaveBeenCalled()
    expect(props.onSelectRow).not.toHaveBeenCalled()
  })

  it('an entity row does not call onPlainRow', () => {
    const { props } = draw()
    tap(rowEl('r1'))
    tap(rowEl('r2'))
    expect(props.onPlainRow).not.toHaveBeenCalled()
  })
})

describe('review fixes (M31, M34)', () => {
  /** A sheet whose first row's node is read live, as the store gives it. */
  function liveSheet(): { sheet: OpenSheet; live: { node: NodeRef | null } } {
    const live: { node: NodeRef | null } = { node: node(7n) }
    const r1 = {
      id: 'r1',
      label: 'Left side',
      detail: '',
      qty: null,
      get node() {
        return live.node
      },
    }
    return { sheet: { ...READY, sections: [{ id: 's1', title: 'Parts', rows: [r1] }] }, live }
  }

  it('a tap on a row whose part was deleted after it drew is a plain tap, not a select', () => {
    const { sheet, live } = liveSheet()
    const { props } = draw(sheet)
    live.node = null
    tap(rowEl('r1'))
    expect(props.onSelectRow).not.toHaveBeenCalled()
    expect(props.onPlainRow).toHaveBeenCalledWith('r1')
  })

  it('a long press on a row whose part was deleted mid-press isolates nothing', () => {
    vi.useFakeTimers()
    const { sheet, live } = liveSheet()
    const { props } = draw(sheet)
    fireEvent.pointerDown(rowEl('r1'), { clientX: 10, clientY: 10 })
    live.node = null
    act(() => {
      vi.advanceTimersByTime(LONG_PRESS_MS)
    })
    expect(props.onLongPressRow).not.toHaveBeenCalled()
  })

  it('the eye of a row whose part was deleted toggles nothing', () => {
    const { sheet, live } = liveSheet()
    const { props } = draw(sheet)
    const eye = within(rowEl('r1')).getByRole('button', { name: 'Hide Left side' })
    live.node = null
    fireEvent.click(eye)
    expect(props.onToggleNode).not.toHaveBeenCalled()
  })

  it('is a dialog named by the list\'s title', () => {
    draw()
    const dialog = screen.getByRole('dialog', { name: 'Label list' })
    expect(dialog).toBe(screen.getByTestId('plugin-sheet'))
  })
})
