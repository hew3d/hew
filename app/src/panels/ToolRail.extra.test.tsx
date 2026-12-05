/**
 * The tool rail's generic extra groups: `extraGroups` (`{ key, label,
 * items }[]`, an item `{ id, label, note, icon, enabled, title }`) and
 * `onRunExtra(id)`. They sit after the tool radiogroup and before Library.
 * An icon is a `data:` URL, drawn only as an `<img>`; null draws a generic
 * icon.
 */

import { fireEvent, render, screen, within } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { ToolRail } from './ToolRail'
import { RAIL_GROUPS, toolsInGroup } from '../tools/toolRegistry'

const ICON = 'data:image/svg+xml;base64,PHN2Zy8+'
const item = (id: string, over: Record<string, unknown> = {}) => ({
  id,
  label: `Label ${id}`,
  note: `Note ${id}`,
  icon: null as string | null,
  enabled: true,
  title: null as string | null,
  ...over,
})
const groups = [
  { key: 'a/one', label: 'First group', items: [item('a:1', { icon: ICON }), item('a:2')] },
  { key: 'b/one', label: 'Second group', items: [item('b:1', { enabled: false, title: 'Cannot now' }), item('b:2', { enabled: false })] },
]
const props = { activeTool: 'Select' as const, onSelectTool: vi.fn(), onOpenLibrary: vi.fn() }
const follows = (a: Node, b: Node) => (a.compareDocumentPosition(b) & Node.DOCUMENT_POSITION_FOLLOWING) !== 0
const button = (id: string) => screen.getByRole('button', { name: `Label ${id}` })

describe.each([false, true])('ToolRail extra groups (narrow=%s)', (narrow) => {
  it('draws each group after the tools and before Library, outside the radiogroup', () => {
    render(<ToolRail {...props} narrow={narrow} extraGroups={groups} />)
    const tools = screen.getByRole('radiogroup', { name: 'Tools' })
    for (const id of ['a:1', 'a:2', 'b:1', 'b:2']) {
      const b = button(id)
      expect(tools.contains(b)).toBe(false)
      expect(follows(tools, b)).toBe(true)
      expect(follows(b, screen.getByRole('button', { name: 'Library' }))).toBe(true)
      expect(b).not.toHaveAttribute('aria-checked')
    }
    expect(follows(button('a:2'), button('b:1'))).toBe(true)
    expect(within(tools).getAllByRole('radio')).toHaveLength(RAIL_GROUPS.flatMap((g) => toolsInGroup(g)).length)
  })

  it('heads each group with its label, or a divider when narrow', () => {
    const { container } = render(<ToolRail {...props} narrow={narrow} extraGroups={groups} />)
    if (narrow) {
      expect(screen.queryByText('First group')).toBeNull()
      expect(container.querySelector('[data-rail-divider="First group"]')).not.toBeNull()
      expect(screen.queryByText('Label a:1')).toBeNull()
    } else {
      expect(follows(screen.getByText('First group'), button('a:1'))).toBe(true)
      expect(follows(button('a:2'), screen.getByText('Second group'))).toBe(true)
      expect(screen.getByText('Label a:1')).toBeInTheDocument()
    }
  })

  it('draws the icon as an img, or a generic icon, with a tooltip naming the item and where it is from', () => {
    render(<ToolRail {...props} narrow={narrow} extraGroups={groups} />)
    const img = button('a:1').querySelector('img')
    expect(img).toHaveAttribute('src', ICON)
    expect(button('a:2').querySelector('img[src^="data:image/svg+xml;base64,PHN2"]')).toBeNull()
    expect(button('a:2').querySelector('svg, img')).not.toBeNull()
    for (const id of ['a:1', 'a:2']) {
      expect(button(id).getAttribute('title')).toContain(`Label ${id}`)
      expect(button(id).getAttribute('title')).toContain(`Note ${id}`)
    }
    expect(button('b:1').getAttribute('title')).toContain('Cannot now')
    expect(button('b:1').getAttribute('title')).toContain('Label b:1')
  })

  it('runs an enabled item and ignores a disabled one, and keeps a group whose items are all disabled', () => {
    const onRunExtra = vi.fn()
    const onSelectTool = vi.fn()
    render(<ToolRail {...props} onSelectTool={onSelectTool} narrow={narrow} extraGroups={groups} onRunExtra={onRunExtra} />)
    fireEvent.click(button('a:2'))
    expect(onRunExtra.mock.calls).toEqual([['a:2']])
    expect(onSelectTool).not.toHaveBeenCalled()
    for (const id of ['b:1', 'b:2']) {
      const b = button(id)
      expect(b.getAttribute('aria-disabled') === 'true' || (b as HTMLButtonElement).disabled).toBe(true)
      fireEvent.click(b)
    }
    expect(onRunExtra).toHaveBeenCalledTimes(1)
  })
})

describe('ToolRail extra text', () => {
  it('shows hostile text as text', () => {
    const text = '<script>alert(1)</script>'
    const { container } = render(<ToolRail {...props} extraGroups={[{ key: 'k', label: text, items: [item('x', { label: text })] }]} />)
    expect(screen.getAllByText(text)).toHaveLength(2)
    expect(container.querySelector('script')).toBeNull()
  })
})
