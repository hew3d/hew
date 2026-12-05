/**
 * The menu bar's generic extension props: items appended to its own menus,
 * extra top-level menus, and a toolbar list under View. The bar knows
 * nothing of where they come from.
 *
 * Props under test (all optional):
 *  - `extraItems`: nodes by menu (`file edit object view draw tools camera
 *    window help`), drawn after that menu's last item, after a separator;
 *    in File, before the Exit group, which stays last.
 *  - `extraMenus`: `{ key, label, items }[]`, drawn between Tools and Window.
 *  - `viewToolbars`: `{ label, items: { key, label, checked }[] }`, a View
 *    submenu; absent while it has no items.
 *  - `onRunExtra(id)`, `onToggleViewToolbar(key)`.
 * An item node is `{ kind: 'item', id, label, note, icon, enabled, title }`.
 */

import { fireEvent, render, screen, within } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { MenuBar, type MenuBarProps } from './MenuBar'

const base: MenuBarProps = {
  name: 'Untitled',
  saveState: '',
  nativeMenuBar: false,
  onNew: vi.fn(),
  onOpen: vi.fn(),
  onSave: vi.fn(),
  onSaveAs: vi.fn(),
  onImport: vi.fn(),
  onExport: vi.fn(),
  onPrint: vi.fn(),
  onUndo: vi.fn(),
  onRedo: vi.fn(),
  canUndo: false,
  canRedo: false,
}

const item = (id: string, over: Record<string, unknown> = {}) => ({
  kind: 'item' as const,
  id,
  label: `Label ${id}`,
  note: `Note ${id}`,
  icon: null as string | null,
  enabled: true,
  title: null as string | null,
  ...over,
})

const ROOTS = ['file', 'edit', 'object', 'view', 'draw', 'tools', 'camera', 'window', 'help'] as const
const NAMES: Record<(typeof ROOTS)[number], string> = {
  file: 'File', edit: 'Edit', object: 'Object', view: 'View', draw: 'Draw', tools: 'Tools', camera: 'Camera', window: 'Window', help: 'Help',
}

const bar = () => screen.getByTestId('menu-bar')
const trigger = (name: string) => within(bar()).getByRole('button', { name })
const open = (name: string) => fireEvent.click(trigger(name))
const triggerNames = () =>
  within(bar())
    .getAllByRole('button')
    .map((b) => b.textContent ?? '')
    .filter((t) => t !== '')
/** The row a menu text sits in: the element that takes the press. */
const row = (label: string): HTMLElement => {
  let el: HTMLElement | null = screen.getByText(label)
  while (el !== null && el.style.justifyContent !== 'space-between') el = el.parentElement
  if (el === null) throw new Error(`no menu row for ${label}`)
  return el
}
const follows = (a: Node, b: Node) => (a.compareDocumentPosition(b) & Node.DOCUMENT_POSITION_FOLLOWING) !== 0

describe('MenuBar extra items', () => {
  beforeEach(() => vi.clearAllMocks())

  it.each(ROOTS)('draws the %s items in that menu only, after its own, and runs one by id', (root) => {
    const onRunExtra = vi.fn()
    render(<MenuBar {...base} extraItems={{ [root]: [item('x:1')] }} onRunExtra={onRunExtra} onToggleLibrary={vi.fn()} />)
    for (const other of ROOTS) {
      open(NAMES[other])
      expect(screen.queryByText('Label x:1') !== null, `${other} while testing ${root}`).toBe(other === root)
      open(NAMES[other])
    }
    open(NAMES[root])
    const mine = row('Label x:1')
    const dropdown = mine.parentElement as HTMLElement
    expect(dropdown.lastElementChild).toBe(mine)
    // A separator sets them off from the menu's own items.
    expect((mine.previousElementSibling as HTMLElement).style.height).toBe('1px')
    fireEvent.mouseDown(mine)
    expect(onRunExtra).toHaveBeenCalledTimes(1)
    expect(onRunExtra).toHaveBeenCalledWith('x:1')
    // The menu closes, as for any item.
    expect(screen.queryByText('Label x:1')).toBeNull()
  })

  it("puts the note in the dim trailing slot a shortcut uses", () => {
    render(<MenuBar {...base} extraItems={{ edit: [item('a')] }} />)
    open('Edit')
    const note = within(row('Label a')).getByText('Note a')
    expect(note).toBe(row('Label a').lastElementChild)
    expect(note.style.direction).toBe(
      // the same style as the Undo shortcut
      (screen.getByText('Ctrl+Z') as HTMLElement).style.direction,
    )
    expect(note.style.color).toBe((screen.getByText('Ctrl+Z') as HTMLElement).style.color)
  })

  it('greys a disabled item, shows its title, and does nothing when pressed', () => {
    const onRunExtra = vi.fn()
    render(
      <MenuBar
        {...base}
        extraItems={{ edit: [item('off', { enabled: false, title: 'Why it is off' }), item('quiet', { enabled: false }), item('on')] }}
        onRunExtra={onRunExtra}
      />,
    )
    open('Edit')
    expect(row('Label off').style.cursor).toBe('default')
    expect(row('Label off')).toHaveAttribute('title', 'Why it is off')
    expect(row('Label quiet').style.cursor).toBe('default')
    expect(row('Label on').style.cursor).toBe('pointer')
    expect(row('Label on')).not.toHaveAttribute('title')
    fireEvent.mouseDown(row('Label off'))
    fireEvent.mouseDown(row('Label quiet'))
    expect(onRunExtra).not.toHaveBeenCalled()
  })

  it('draws separators and a one-level submenu in order', () => {
    const onRunExtra = vi.fn()
    render(
      <MenuBar
        {...base}
        extraItems={{ edit: [item('a'), { kind: 'separator' }, { kind: 'submenu', label: 'More things', items: [item('b'), { kind: 'separator' }, item('c')] }] }}
        onRunExtra={onRunExtra}
      />,
    )
    open('Edit')
    const sub = screen.getByText('More things')
    expect(follows(screen.getByText('Label a'), sub)).toBe(true)
    expect(screen.queryByText('Label b')).toBeNull()
    fireEvent.mouseEnter(sub)
    expect(follows(screen.getByText('Label b'), screen.getByText('Label c'))).toBe(true)
    fireEvent.mouseDown(row('Label c'))
    expect(onRunExtra).toHaveBeenCalledWith('c')
  })

  it('draws a Window menu for contributed items alone', () => {
    const { rerender } = render(<MenuBar {...base} />)
    expect(within(bar()).queryByRole('button', { name: 'Window' })).toBeNull()
    rerender(<MenuBar {...base} extraItems={{ window: [] }} />)
    expect(within(bar()).queryByRole('button', { name: 'Window' })).toBeNull()
    rerender(<MenuBar {...base} extraItems={{ window: [item('w')] }} />)
    open('Window')
    const mine = screen.getByText('Label w')
    // Nothing of its own before it: no separator opens the menu.
    const dropdown = row('Label w').parentElement as HTMLElement
    expect(dropdown.firstElementChild).toBe(row('Label w'))
    expect(mine).toBeInTheDocument()
  })

  it('appends Help items after the last first-party item, with and without the update check', () => {
    const { unmount } = render(<MenuBar {...base} onCheckForUpdates={vi.fn()} onToggleDebugLog={vi.fn()} extraItems={{ help: [item('h')] }} />)
    open('Help')
    expect(follows(screen.getByText('Check for Updates…'), screen.getByText('Label h'))).toBe(true)
    unmount()
    render(<MenuBar {...base} onToggleDebugLog={vi.fn()} extraItems={{ help: [item('h')] }} />)
    open('Help')
    expect(follows(screen.getByText('Debug Log'), screen.getByText('Label h'))).toBe(true)
  })

  it('puts File items after Print… and before the Exit group, which stays last', () => {
    render(<MenuBar {...base} onExit={vi.fn()} extraItems={{ file: [item('f')] }} />)
    open('File')
    const mine = row('Label f')
    const exit = row('Exit')
    expect(follows(row('Print…'), mine)).toBe(true)
    expect(follows(mine, exit)).toBe(true)
    expect((exit.parentElement as HTMLElement).lastElementChild).toBe(exit)
    // Separators set the items off from Print… and from Exit.
    expect((mine.previousElementSibling as HTMLElement).style.height).toBe('1px')
    expect((exit.previousElementSibling as HTMLElement).style.height).toBe('1px')
  })
})

describe('MenuBar extra menus', () => {
  const menus = [
    { key: 'one', label: 'Same Name', items: [item('one:a')] },
    { key: 'two', label: 'Same Name', items: [item('two:a', { enabled: false, title: 'Off' })] },
    { key: 'three', label: 'Third', items: [item('three:a')] },
  ]

  it('puts them between Tools and Window, in the order given', () => {
    render(<MenuBar {...base} onToggleLibrary={vi.fn()} extraMenus={menus} />)
    const names = triggerNames()
    const from = names.indexOf('Tools')
    expect(names.slice(from, from + 5)).toEqual(['Tools', 'Same Name', 'Same Name', 'Third', 'Window'])
  })

  it('opens each on its own, even with the same label, and runs its items', () => {
    const onRunExtra = vi.fn()
    render(<MenuBar {...base} extraMenus={menus} onRunExtra={onRunExtra} />)
    const [first, second] = within(bar()).getAllByRole('button', { name: 'Same Name' })
    fireEvent.click(first)
    expect(screen.getByText('Label one:a')).toBeInTheDocument()
    expect(screen.queryByText('Label two:a')).toBeNull()
    // Menu mode: hovering another trigger switches.
    fireEvent.mouseEnter(second)
    expect(screen.queryByText('Label one:a')).toBeNull()
    expect(row('Label two:a')).toHaveAttribute('title', 'Off')
    fireEvent.mouseEnter(trigger('Third'))
    fireEvent.mouseDown(row('Label three:a'))
    expect(onRunExtra).toHaveBeenCalledWith('three:a')
    expect(screen.queryByText('Label three:a')).toBeNull()
  })

  it('closes on Escape like any menu', () => {
    render(<MenuBar {...base} extraMenus={menus} />)
    open('Third')
    fireEvent.keyDown(document, { key: 'Escape' })
    expect(screen.queryByText('Label three:a')).toBeNull()
  })
})

describe('MenuBar View toolbar list', () => {
  const toolbars = {
    label: 'Bars given by the host',
    items: [
      { key: 'a/one', label: 'First bar', checked: true },
      { key: 'b/one', label: 'Second bar', checked: false },
    ],
  }

  it('lists them with check marks and toggles one by key', () => {
    const onToggleViewToolbar = vi.fn()
    render(<MenuBar {...base} viewToolbars={toolbars} onToggleViewToolbar={onToggleViewToolbar} />)
    open('View')
    fireEvent.mouseEnter(screen.getByText('Bars given by the host'))
    expect(row('First bar').textContent).toContain('✓')
    expect(row('Second bar').textContent).not.toContain('✓')
    fireEvent.mouseDown(row('Second bar'))
    expect(onToggleViewToolbar).toHaveBeenCalledWith('b/one')
    expect(screen.queryByText('Second bar')).toBeNull()
  })

  it('is absent when there are none', () => {
    render(<MenuBar {...base} viewToolbars={{ label: 'Bars given by the host', items: [] }} />)
    open('View')
    expect(screen.queryByText('Bars given by the host')).toBeNull()
  })

  it('comes before contributed View items', () => {
    render(<MenuBar {...base} viewToolbars={toolbars} extraItems={{ view: [item('v')] }} />)
    open('View')
    expect(follows(screen.getByText('Bars given by the host'), screen.getByText('Label v'))).toBe(true)
  })
})

describe('MenuBar extra text', () => {
  it('shows hostile text as text', () => {
    const text = '<img src=x onerror=alert(1)>'
    render(<MenuBar {...base} extraMenus={[{ key: 'k', label: 'M', items: [item('a', { label: text, note: `${text} n`, title: text, enabled: false })] }]} />)
    open('M')
    expect(screen.getByText(text)).toBeInTheDocument()
    expect(bar().querySelector('img')).toBeNull()
  })
})
