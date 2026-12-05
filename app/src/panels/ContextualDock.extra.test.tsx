/**
 * The contextual dock's generic extra verbs: `extraVerbs`
 * (`{ id, label, note, icon, enabled, title }[]`), appended after the dock's
 * own and run through the same `onRun(id)`. They are greyed when disabled,
 * never filtered by the first-party gates or the hover preview.
 */

import { fireEvent, render, screen } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { ContextualDock } from './ContextualDock'
import type { NodeRef } from './treeModel'

const ICON = 'data:image/svg+xml;base64,PHN2Zy8+'
const verb = (id: string, over: Record<string, unknown> = {}) => ({
  id,
  label: `Label ${id}`,
  note: `Note ${id}`,
  icon: null as string | null,
  enabled: true,
  title: null as string | null,
  ...over,
})
const obj = (id: bigint): NodeRef => ({ kind: 'object', id })
const chip = (id: string) => screen.getByTestId('contextual-dock').querySelector<HTMLButtonElement>(`[data-dock-verb="${id}"]`)!
const order = () => [...screen.getByTestId('contextual-dock').querySelectorAll('[data-dock-verb]')].map((b) => b.getAttribute('data-dock-verb'))

describe('ContextualDock extra verbs', () => {
  it.each<[string, NodeRef[], boolean]>([
    ['nothing selected', [], false],
    ['an object', [obj(1n)], false],
    ['two objects', [obj(1n), obj(2n)], false],
    ['a sketch', [{ kind: 'sketch', id: 3n }], false],
    ['a hovered sketch region', [], true],
  ])('appends them after the first-party verbs with %s', (_name, selectedIds, hovering) => {
    render(<ContextualDock selectedIds={selectedIds} hoveringSketchRegion={hovering} onRun={vi.fn()} extraVerbs={[verb('x:1'), verb('x:2')]} />)
    expect(order().slice(-2)).toEqual(['x:1', 'x:2'])
    expect(order().length).toBeGreaterThan(2)
    // The hover preview greys first-party verbs, not these.
    expect(chip('x:1').disabled).toBe(false)
  })

  it('shows the label and the note, and the icon as an img or a generic one', () => {
    render(<ContextualDock selectedIds={[]} onRun={vi.fn()} extraVerbs={[verb('a', { icon: ICON }), verb('b')]} />)
    expect(chip('a')).toHaveTextContent('Label a')
    expect(chip('a')).toHaveTextContent('Note a')
    expect(chip('a').querySelector('img')).toHaveAttribute('src', ICON)
    expect(chip('b').querySelector('svg, img')).not.toBeNull()
    expect(chip('a').getAttribute('title')).toContain('Label a')
  })

  it('runs an enabled one through onRun and ignores a disabled one, which shows its title', () => {
    const onRun = vi.fn()
    render(<ContextualDock selectedIds={[]} onRun={onRun} extraVerbs={[verb('a'), verb('b', { enabled: false, title: 'Cannot now' }), verb('c', { enabled: false })]} />)
    expect(chip('b')).toBeDisabled()
    expect(chip('c')).toBeDisabled()
    expect(chip('b').getAttribute('title')).toContain('Cannot now')
    fireEvent.click(chip('b'))
    fireEvent.click(chip('c'))
    expect(onRun).not.toHaveBeenCalled()
    fireEvent.click(chip('a'))
    expect(onRun.mock.calls).toEqual([['a']])
  })

  it('has no dock for guides or annotations alone, extras or not', () => {
    render(<ContextualDock selectedIds={[]} others={1} onRun={vi.fn()} extraVerbs={[verb('a')]} />)
    expect(screen.queryByTestId('contextual-dock')).toBeNull()
  })

  it('shows hostile text as text', () => {
    const text = '<img src=x onerror=alert(1)>'
    render(<ContextualDock selectedIds={[]} onRun={vi.fn()} extraVerbs={[verb('a', { label: text, note: `${text}n` })]} />)
    expect(chip('a')).toHaveTextContent(text)
    expect(chip('a').querySelector('img')).toBeNull()
  })
})
