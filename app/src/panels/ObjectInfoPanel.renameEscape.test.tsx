/**
 * Escape in an Object Info name field abandons the edit
 * (docs/design/v16/working-in-a-model.md, decision 30).
 */
import { act, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import type { Scene as WasmScene } from '../wasm/loader'
import { ObjectInfoPanel } from './ObjectInfoPanel'
import type { NodeRef } from './treeModel'

const atWindow = vi.fn()
afterEach(() => window.removeEventListener('keydown', atWindow))

function setup(kind: 'object' | 'instance') {
  const set_node_name = vi.fn()
  const set_component_name = vi.fn()
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  const scene: any = {
    top_level_nodes: () => [],
    group_members: () => [],
    object_name: () => 'Shelf',
    object_solid: () => true,
    object_drawing_planes: () => new Float64Array(0),
    instance_name: () => 'Left',
    instance_def: () => 9n,
    component_name: () => 'Door',
    instances_of: () => new BigUint64Array([1n]),
    is_linked: () => false,
    node_tags: () => [],
    node_parent: () => undefined,
    object_materials: () => [],
    instance_expanded_members: () => [],
    instance_expanded_inherited: () => [],
    component_member_objects: () => new BigUint64Array(),
    instance_pose: () => undefined,
    object_mesh: () => ({ positions: () => new Float32Array(), free: () => {} }),
    set_node_name,
    set_component_name,
  }
  const ids: NodeRef[] = [{ kind, id: 1n }]
  render(
    <ObjectInfoPanel
      scene={scene as WasmScene}
      docRev={0}
      selectedIds={ids}
      onNameChanged={vi.fn()}
      onGeometryChanged={vi.fn()}
      onTagsChanged={vi.fn()}
      onSelectMany={vi.fn()}
    />,
  )
  return { set_node_name, set_component_name }
}

const nameInput = () => screen.getByText('Name', { selector: 'div' }).nextElementSibling as HTMLInputElement

const FIELDS = [
  ['Name', 'object', nameInput, 'Shelf', 'set_node_name'],
  ['Definition Name', 'instance', () => screen.getByRole('textbox', { name: 'Definition Name' }) as HTMLInputElement, 'Door', 'set_component_name'],
  ['Instance Name', 'instance', () => screen.getByRole('textbox', { name: 'Instance Name' }) as HTMLInputElement, 'Left', 'set_node_name'],
] as const

describe.each(FIELDS)('Escape in the %s field', (_label, kind, field, shown, writer) => {
  it('restores the shown name, leaves the field, commits nothing and stops there', () => {
    const calls = setup(kind)
    const input = field()
    act(() => input.focus())
    fireEvent.change(input, { target: { value: 'typed' } })
    atWindow.mockClear()
    window.addEventListener('keydown', atWindow)
    act(() => { fireEvent.keyDown(input, { key: 'Escape' }) })
    expect(input).toHaveValue(shown)
    expect(document.activeElement).not.toBe(input)
    expect(calls[writer]).not.toHaveBeenCalled()
    expect(atWindow).not.toHaveBeenCalled()
  })

  it('does not stop the next edit from committing', () => {
    const calls = setup(kind)
    const input = field()
    act(() => input.focus())
    fireEvent.change(input, { target: { value: 'typed' } })
    act(() => { fireEvent.keyDown(input, { key: 'Escape' }) })
    act(() => input.focus())
    fireEvent.change(input, { target: { value: 'Second' } })
    act(() => input.blur())
    expect(calls[writer]).toHaveBeenCalledTimes(1)
    expect(calls[writer].mock.calls[0].at(-1)).toBe('Second')
  })
})
