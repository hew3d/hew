/** Audit: dragging rows in the Outliner. */
import { fireEvent, render, screen } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { DocumentTree } from './DocumentTree'
import { nodeKey, type NodeRef } from './treeModel'
import type { Scene as WasmScene } from '../wasm/loader'

/** Two groups at the top level; group 1 "Frame" holds object 3 "Leg". */
function scene(): WasmScene {
  const names: Record<string, string> = { 'group:1': 'Frame', 'group:2': 'Shelf', 'object:3': 'Leg' }
  return {
    top_level_nodes: () => [{ kind: 'group', id: 1n }, { kind: 'group', id: 2n }],
    group_members: (g: bigint) => (g === 1n ? [{ kind: 'object', id: 3n }] : []),
    object_ids: () => [3n],
    sketch_ids: () => [],
    sketch_island_ids: () => [],
    sketch_plane: () => undefined,
    node_parent: (kind: number, id: bigint) => (kind === 0 && id === 3n ? 1n : undefined),
    object_name: () => names['object:3'],
    group_name: (id: bigint) => names[`group:${id}`],
    instance_name: () => undefined,
    instance_def: () => undefined,
    is_linked: () => false,
    component_name: () => undefined,
    object_drawing_planes: () => new Float64Array(0),
  } as unknown as WasmScene
}

const props = (s: WasmScene) => ({
  scene: s,
  docRev: 0,
  docGeneration: 0,
  watertightMap: new Map<bigint, boolean>(),
  activeContext: [] as NodeRef[],
  sessionStack: [],
  sessionMembers: null,
  onEnterContext: vi.fn(),
  onExitContext: vi.fn(),
  onSetContextDepth: vi.fn(),
  onSelect: vi.fn(),
  hiddenKeys: new Set<string>(),
  onToggleHidden: vi.fn(),
  onSetHiddenMany: vi.fn(),
})

const rowOf = (key: string): Element => document.querySelector(`[data-drop-target="${key}"]`)!

/** Press on `from`, move past the drag threshold, then release over `onto`. */
const press = (from: Element) => fireEvent.pointerDown(from, { button: 0, clientX: 0, clientY: 0 })
function release(onto: Element): void {
  document.elementFromPoint = () => onto
  fireEvent(window, new MouseEvent('pointermove', { clientX: 40, clientY: 40 }))
  fireEvent(window, new MouseEvent('pointerup', { clientX: 40, clientY: 40 }))
}

describe('Outliner drag', () => {
  // H6
  it('keeps a selected child inside its selected group when both are dragged', () => {
    Element.prototype.scrollIntoView = () => {}
    const onReparent = vi.fn()
    const s = scene()
    const selected: NodeRef[] = [{ kind: 'group', id: 1n }, { kind: 'object', id: 3n }]
    render(<DocumentTree {...props(s)} selectedIds={selected} onReparent={onReparent} />)
    // The child row is on screen: the selection opens its group.
    expect(screen.getByText('Leg')).toBeInTheDocument()
    press(rowOf(nodeKey(selected[0])))
    release(rowOf('group:2'))
    expect(onReparent).toHaveBeenCalledWith([{ kind: 'group', id: 1n }], 2n)
  })

  // H16
  it('judges a drop by what is open when the button is released', () => {
    Element.prototype.scrollIntoView = () => {}
    const onReparent = vi.fn()
    const onDropRefused = vi.fn()
    const s = scene()
    const open = [{ node: { kind: 'group', id: 1n } as NodeRef, label: 'Frame' }]
    const ui = (sessionStack: typeof open) => (
      <DocumentTree {...props(s)} selectedIds={[]} sessionStack={sessionStack} onReparent={onReparent} onDropRefused={onDropRefused} />
    )
    const view = render(ui(open))
    press(rowOf('group:2'))
    // The open group closes while the drag is held (Escape, or Undo).
    view.rerender(ui([]))
    release(rowOf('group:1'))
    expect(onDropRefused.mock.calls).toEqual([])
    expect(onReparent).toHaveBeenCalledWith([{ kind: 'group', id: 2n }], 1n)
  })
})

describe('a row rename and a press on another row', () => {
  // Q6
  it('keeps what was typed, and Enter still commits it', () => {
    Element.prototype.scrollIntoView = () => {}
    const onRename = vi.fn()
    const linked = {
      ...scene(),
      top_level_nodes: () => [{ kind: 'instance', id: 4n }, { kind: 'instance', id: 5n }],
      instance_def: () => 40n,
      is_linked: () => true,
      definition_usage: () => 2,
      instances_of: () => [4n, 5n],
      owner_definition: () => undefined,
      component_has_nested_members: () => false,
      component_name: () => 'Leg',
      component_member_objects: () => [3n],
    } as unknown as WasmScene
    const actions = { onUnlink: vi.fn(), onUnlinkAll: vi.fn(), onMakeComponent: vi.fn(), onSelectCopies: vi.fn(), onRename }
    render(<DocumentTree {...props(linked)} selectedIds={[]} onReparent={vi.fn()} linkedActions={actions} />)
    fireEvent.click(screen.getAllByTestId('outliner-copies-button')[0])
    fireEvent.click(screen.getByRole('menuitem', { name: 'Rename' }))
    const input = screen.getByTestId('outliner-row-rename')
    fireEvent.change(input, { target: { value: 'Back leg' } })
    press(rowOf(nodeKey({ kind: 'instance', id: 5n })))
    fireEvent(window, new MouseEvent('pointerup'))
    expect(screen.queryByTestId('outliner-row-rename')).toBe(input)
    fireEvent.keyDown(input, { key: 'Enter' })
    expect(onRename).toHaveBeenCalledWith({ kind: 'instance', id: 4n }, 'Back leg')
  })
})
