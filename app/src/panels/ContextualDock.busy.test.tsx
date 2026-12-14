/**
 * The contextual dock while a plugin command holds the document
 * (docs/design/lost-actions.md D10, D12, D20): a blocked verb is greyed with
 * the reason and stays in place; hidden verbs stay hidden.
 */
import { act, fireEvent, render } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { setBusy } from '../api/busyState'
import { busyBlocks } from '../busy/commandClass'
import { ContextualDock, type ContextualDockProps } from './ContextualDock'
import type { DockGates } from './dockLogic'
import type { NodeRef } from './treeModel'

const REASON = 'Waiting for Cut List to finish'
const hold = () => act(() => setBusy({ plugin: 'com.example.parts', pluginName: 'Parts', label: 'Cut List', startedAt: 0, cancel: () => {} }))
const release = () => act(() => setBusy(null))

afterEach(() => release())

const node = (kind: NodeRef['kind'], id = 1n) => ({ kind, id }) as NodeRef
const all: DockGates = { canGroup: true, canMakeComponent: true, canBoolean: true, canSaveToLibrary: true, canLock: true }
const none: DockGates = { canGroup: false, canMakeComponent: false }

const VARIANTS: [string, Partial<ContextualDockProps> & { selectedIds: NodeRef[] }][] = [
  ['nothing selected', { selectedIds: [] }],
  ['hovering a sketch region', { selectedIds: [], hoveringSketchRegion: true }],
  ['an object', { selectedIds: [node('object')], gates: all }],
  ['an object, little applies', { selectedIds: [node('object')], gates: none }],
  ['a group', { selectedIds: [node('group')], gates: all }],
  ['an instance', { selectedIds: [node('instance')], gates: all }],
  ['a linked copy', { selectedIds: [node('instance')], gates: { ...all, canUnlink: true, canUnlinkAll: true, linkedKind: 'object' } }],
  ['a linked set of one', { selectedIds: [node('instance')], gates: { ...all, presentedKind: 'group' } }],
  ['several', { selectedIds: [node('object'), node('object', 2n)], gates: all }],
  ['several, no boolean', { selectedIds: [node('object'), node('object', 2n)], gates: none }],
  ['a sketch', { selectedIds: [node('sketch')], gates: all }],
  ['a locked object', { selectedIds: [node('object')], gates: { ...all, canLock: false, canUnlock: true } }],
]

const verbs = (c: HTMLElement) => Array.from(c.querySelectorAll<HTMLButtonElement>('[data-dock-verb]'))
const ids = (c: HTMLElement) => verbs(c).map((b) => b.dataset.dockVerb as string)
const state = (c: HTMLElement) => verbs(c).map((b) => ({ id: b.dataset.dockVerb, disabled: b.disabled, title: b.getAttribute('title') }))

describe.each(VARIANTS)('ContextualDock while held: %s', (_name, variant) => {
  it('keeps the same verbs, each blocked one disabled with the reason', () => {
    const onRun = vi.fn()
    const { container } = render(<ContextualDock {...variant} onRun={onRun} />)
    const free = ids(container)
    expect(free.length).toBeGreaterThan(0)
    hold()
    expect(ids(container)).toEqual(free)
    for (const button of verbs(container)) {
      const id = button.dataset.dockVerb as string
      onRun.mockClear()
      fireEvent.click(button)
      if (busyBlocks(id, true)) {
        expect(button, id).toBeDisabled()
        expect(button, id).toHaveAttribute('aria-disabled', 'true')
        expect(button, id).toHaveAttribute('title', REASON)
        // A disabled control keeps its tooltip (D20), which needs the pointer.
        expect(button.style.pointerEvents, id).not.toBe('none')
        expect(onRun, id).not.toHaveBeenCalled()
      } else {
        expect(button, id).toBeEnabled()
        expect(onRun, id).toHaveBeenCalledWith(id)
      }
    }
  })

  it('updates in place and comes back as it was', () => {
    const { container } = render(<ContextualDock {...variant} onRun={vi.fn()} />)
    const buttons = verbs(container)
    const free = state(container)
    hold()
    expect(buttons.every((b) => b.isConnected)).toBe(true)
    release()
    expect(buttons.every((b) => b.isConnected)).toBe(true)
    expect(state(container)).toEqual(free)
  })
})

describe('ContextualDock while held: the active tool', () => {
  it('stays marked', () => {
    const { container } = render(<ContextualDock selectedIds={[node('object')]} gates={all} activeToolId="tool-move" onRun={vi.fn()} />)
    hold()
    expect(container.querySelector('[data-dock-verb="tool-move"]')).toHaveAttribute('aria-pressed', 'true')
  })
})
