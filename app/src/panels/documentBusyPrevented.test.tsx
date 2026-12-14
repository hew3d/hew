/**
 * Ledger row `document_busy` moves `late` -> `prevented`: while a plugin
 * command holds the document (busyState set), the controls that would edit
 * it show DISABLED WITH THE REASON, so nothing is refused after the click
 * and no DocumentBusy toast fires.
 *
 * Contract these tests pin (the implementation chooses how):
 *  - the panels and the menu read the shared busy store (`api/busyState`),
 *    not a prop the test would have to pass;
 *  - "disabled" is the native `disabled` attribute, a read-only field, or a
 *    control that is absent; a mutating handler never reaches the kernel;
 *  - "with the reason" is a tooltip (title) or visible text saying
 *    "Waiting for <command label> to finish".
 */
import { act, fireEvent, render, screen, within } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { setBusy } from '../api/busyState'
import { MenuBar, type MenuBarProps } from './MenuBar'
import { ObjectInfoPanel } from './ObjectInfoPanel'
import { TagsPanel } from './TagsPanel'
import { DocumentTree } from './DocumentTree'
import type { Scene as WasmScene } from '../wasm/loader'
import type { NodeRef } from './treeModel'

const hold = (): void =>
  act(() => setBusy({ plugin: 'com.example.parts', pluginName: 'Parts Lists', label: 'Cut list', startedAt: 0, cancel: () => {} }))

afterEach(() => act(() => setBusy(null)))

const reasonOf = (el: HTMLElement): string =>
  `${el.getAttribute('title') ?? ''} ${el.getAttribute('aria-label') ?? ''} ${el.getAttribute('aria-description') ?? ''}`
/** D7: the reason names the running command by its label. */
const namesThePlugin = (text: string): boolean => /Waiting for Cut list to finish/.test(text)

// eslint-disable-next-line @typescript-eslint/no-explicit-any
const makeScene = (o: Record<string, any> = {}): WasmScene =>
  ({
    top_level_nodes: () => [],
    group_members: () => [],
    object_name: () => undefined,
    object_drawing_planes: () => new Float64Array(0),
    ...o,
  }) as unknown as WasmScene

// --------------------------------------------------------------------------
// Edit > Undo / Redo (menus:silent, keyboard shortcuts:silent, busy)
// --------------------------------------------------------------------------

const menuProps: MenuBarProps = {
  name: 'Untitled', saveState: '', nativeMenuBar: false,
  onNew: vi.fn(), onOpen: vi.fn(), onSave: vi.fn(), onSaveAs: vi.fn(), onImport: vi.fn(),
  onExport: vi.fn(), onPrint: vi.fn(), onUndo: vi.fn(), onRedo: vi.fn(), canUndo: true, canRedo: true,
}

describe('document_busy: Edit menu', () => {
  it.each([
    ['Undo', 'onUndo'],
    ['Redo', 'onRedo'],
  ] as const)('%s is disabled with the plugin reason while a command holds the document', (label, cb) => {
    hold()
    const handler = vi.fn()
    render(<MenuBar {...menuProps} {...{ [cb]: handler }} />)
    fireEvent.click(screen.getByText('Edit'))
    const row = screen.getByText(label).closest('div[title], div') as HTMLElement
    // The row carrying the label also carries the tooltip.
    const withTitle = screen.getByText(label).closest('[title]') as HTMLElement | null
    expect(withTitle, `${label} row has a title giving the reason`).not.toBeNull()
    expect(namesThePlugin(reasonOf(withTitle as HTMLElement))).toBe(true)
    fireEvent.mouseDown(row)
    expect(handler).not.toHaveBeenCalled()
  })

  it('Undo works again once the command ends', () => {
    hold()
    const onUndo = vi.fn()
    render(<MenuBar {...menuProps} onUndo={onUndo} />)
    act(() => setBusy(null))
    fireEvent.click(screen.getByText('Edit'))
    fireEvent.mouseDown(screen.getByText('Undo'))
    expect(onUndo).toHaveBeenCalledOnce()
  })
})

// --------------------------------------------------------------------------
// Object Info (Object Info:toast)
// --------------------------------------------------------------------------

describe('document_busy: Object Info', () => {
  const obj = (id: bigint): NodeRef => ({ kind: 'object', id })
  const busyError = () => new Error('DocumentBusy: a plugin command holds the document')
  function scene(spies: Record<string, ReturnType<typeof vi.fn>>) {
    return makeScene({
      top_level_nodes: () => [{ kind: 'object', id: 1n }, { kind: 'object', id: 2n }],
      node_tags: () => [],
      object_solid: () => true,
      object_name: (id: bigint) => `Obj${id}`,
      group_name: () => undefined,
      object_materials: () => [],
      node_parent: () => undefined,
      node_locked: () => false,
      node_frozen: () => undefined,
      ...spies,
    })
  }
  const base = {
    docRev: 0, onNameChanged: vi.fn(), onGeometryChanged: vi.fn(), onTagsChanged: vi.fn(), onSelectMany: vi.fn(),
  }

  it('the name field is read-only and a rename never reaches the kernel or toasts', () => {
    hold()
    const rename = vi.fn(() => { throw busyError() })
    const onToast = vi.fn()
    render(<ObjectInfoPanel {...base} onToast={onToast} scene={scene({ set_node_name: rename })} selectedIds={[obj(1n)]} />)
    const input = screen.getAllByRole('textbox')[0] as HTMLInputElement
    expect(input.readOnly || input.disabled).toBe(true)
    fireEvent.change(input, { target: { value: 'Renamed' } })
    fireEvent.blur(input)
    expect(rename).not.toHaveBeenCalled()
    expect(onToast).not.toHaveBeenCalled()
  })

  it('the Locked checkbox is disabled and a click never reaches the kernel', () => {
    hold()
    const set = vi.fn(() => { throw busyError() })
    const onToast = vi.fn()
    render(<ObjectInfoPanel {...base} onToast={onToast} scene={scene({ set_nodes_locked: set })} selectedIds={[obj(1n)]} />)
    const box = within(screen.getByTestId('object-info-locked')).getByRole('checkbox') as HTMLInputElement
    expect(box.disabled).toBe(true)
    fireEvent.click(box)
    expect(set).not.toHaveBeenCalled()
    expect(onToast).not.toHaveBeenCalled()
  })

  it('Add tag is withheld or disabled', () => {
    hold()
    render(<ObjectInfoPanel {...base} scene={scene({})} selectedIds={[obj(1n)]} />)
    const add = screen.queryByLabelText('Add tag') as HTMLButtonElement | null
    expect(add === null || add.disabled).toBe(true)
  })

  it('the panel says why, in words naming the plugin', () => {
    hold()
    render(<ObjectInfoPanel {...base} scene={scene({})} selectedIds={[obj(1n)]} />)
    const text = document.body.textContent ?? ''
    const titles = Array.from(document.querySelectorAll('[title]')).map((e) => e.getAttribute('title') ?? '').join(' ')
    expect(namesThePlugin(`${text} ${titles}`)).toBe(true)
  })

  it('a free document keeps every field editable (control)', () => {
    const rename = vi.fn()
    render(<ObjectInfoPanel {...base} scene={scene({ set_node_name: rename })} selectedIds={[obj(1n)]} />)
    expect((screen.getAllByRole('textbox')[0] as HTMLInputElement).readOnly).toBe(false)
    expect(screen.getByLabelText('Add tag')).toBeTruthy()
  })
})

// --------------------------------------------------------------------------
// Tags (Tags:toast)
// --------------------------------------------------------------------------

describe('document_busy: Tags panel', () => {
  const scene = makeScene({
    object_ids: () => new BigUint64Array([1n]),
    group_ids: () => new BigUint64Array(),
    instance_ids: () => new BigUint64Array(),
    node_tags: () => ['Oak'],
    tag_meta_paths: () => [] as string[],
    tag_meta_hidden: () => new Uint8Array(),
  })
  const props = { docRev: 0, hiddenTagPaths: new Set<string>(), onToggleTagPath: vi.fn() }

  it('Delete tag is disabled with the plugin reason and does nothing when clicked', () => {
    hold()
    const onDeleteTag = vi.fn()
    render(<TagsPanel {...props} onDeleteTag={onDeleteTag} scene={scene} />)
    const del = screen.getByLabelText('Delete tag Oak') as HTMLButtonElement
    expect(del.disabled || del.getAttribute('aria-disabled') === 'true').toBe(true)
    expect(namesThePlugin(reasonOf(del))).toBe(true)
    fireEvent.click(del)
    expect(onDeleteTag).not.toHaveBeenCalled()
  })

  it('renaming a tag cannot start (double-click opens no editor, nothing is committed)', () => {
    hold()
    const onRenameTag = vi.fn(() => null)
    render(<TagsPanel {...props} onDeleteTag={vi.fn()} onRenameTag={onRenameTag} scene={scene} />)
    fireEvent.doubleClick(screen.getByText('Oak'))
    expect(screen.queryByLabelText('Tag name')).toBeNull()
    expect(onRenameTag).not.toHaveBeenCalled()
  })
})

// --------------------------------------------------------------------------
// Outliner (Outliner:toast)
// --------------------------------------------------------------------------

describe('document_busy: Outliner', () => {
  const linked = makeScene({
    top_level_nodes: () => [{ kind: 'instance', id: 4n }, { kind: 'instance', id: 5n }],
    node_parent: () => undefined, sketch_ids: () => [], object_ids: () => [], sketch_island_ids: () => [],
    sketch_plane: () => undefined, instance_name: () => undefined, instance_def: () => 40n,
    is_linked: () => true, definition_usage: () => 2, instances_of: () => [4n, 5n],
    owner_definition: () => undefined, component_has_nested_members: () => false,
    component_name: () => 'Leg', component_member_objects: () => [9n],
  })
  const props = {
    docRev: 0, docGeneration: 0, watertightMap: new Map<bigint, boolean>(), selectedIds: [], activeContext: [],
    sessionStack: [], sessionMembers: null, onEnterContext: vi.fn(), onExitContext: vi.fn(),
    onSetContextDepth: vi.fn(), hiddenKeys: new Set<string>(), onToggleHidden: vi.fn(),
    onSetHiddenMany: vi.fn(), onReparent: vi.fn(), onSelect: vi.fn(),
  }
  const actions = () => ({
    onUnlink: vi.fn(), onUnlinkAll: vi.fn(), onMakeComponent: vi.fn(), onSelectCopies: vi.fn(), onRename: vi.fn(),
  })

  it.each([
    ['Unlink', 'onUnlink'],
    ['Unlink all', 'onUnlinkAll'],
    ['Make component', 'onMakeComponent'],
    ['Rename', 'onRename'],
  ] as const)('the copies menu item "%s" is disabled with the plugin reason', (name, cb) => {
    hold()
    const a = actions()
    render(<DocumentTree {...props} scene={linked} linkedActions={a} />)
    fireEvent.click(screen.getAllByTestId('outliner-copies-button')[0])
    const item = screen.getByRole('menuitem', { name }) as HTMLButtonElement
    expect(item.disabled || item.getAttribute('aria-disabled') === 'true').toBe(true)
    expect(namesThePlugin(reasonOf(item))).toBe(true)
    fireEvent.click(item)
    expect(a[cb]).not.toHaveBeenCalled()
  })

  it('"Select all copies" only changes the selection, so it stays available', () => {
    hold()
    const a = actions()
    render(<DocumentTree {...props} scene={linked} linkedActions={a} />)
    fireEvent.click(screen.getAllByTestId('outliner-copies-button')[0])
    fireEvent.click(screen.getByRole('menuitem', { name: 'Select all copies' }))
    expect(a.onSelectCopies).toHaveBeenCalledOnce()
  })
})

// --------------------------------------------------------------------------
// Track B (D5, D10, D24): busy beginning mid-edit, drag and rename reasons
// --------------------------------------------------------------------------

describe('document_busy (track B): Object Info mid-edit', () => {
  const baseProps = {
    docRev: 0, onNameChanged: vi.fn(), onGeometryChanged: vi.fn(), onTagsChanged: vi.fn(), onSelectMany: vi.fn(),
  }
  const flatSheetJson = JSON.stringify({
    rows: [{
      object: '1', name: null, definition: null, definition_name: null, placements: 1, instances: [],
      accepted: false, family: null, verdict: { kind: 'flat_sheet', holes: 0 }, rims: [],
      branching_vertices: 0, islands: 1,
    }],
    families: [], counts: {},
  })

  it('D5: a name typed before busy began reverts to the document value when the blur commit is blocked', () => {
    const rename = vi.fn()
    const sc = makeScene({
      top_level_nodes: () => [{ kind: 'object', id: 1n }],
      node_tags: () => [], object_solid: () => true, object_name: () => 'Obj1', group_name: () => undefined,
      object_materials: () => [], node_parent: () => undefined, node_locked: () => false,
      node_frozen: () => undefined, set_node_name: rename,
    })
    render(<ObjectInfoPanel {...baseProps} scene={sc} selectedIds={[{ kind: 'object', id: 1n }]} />)
    const input = screen.getAllByRole('textbox')[0] as HTMLInputElement
    fireEvent.change(input, { target: { value: 'Typed while free' } })
    expect(input.value).toBe('Typed while free')
    hold()
    fireEvent.blur(input)
    expect(rename).not.toHaveBeenCalled()
    // No stale typed text: the field shows what the document holds.
    expect((screen.getAllByRole('textbox')[0] as HTMLInputElement).value).toBe('Obj1')
  })

  it('D5: an open Add Thickness popover shows the busy reason when busy begins, instead of closing silently', () => {
    const sc = makeScene({
      top_level_nodes: () => [{ kind: 'object', id: 1n }],
      node_tags: () => [], object_solid: () => false, object_name: () => undefined, group_name: () => undefined,
      object_materials: () => [], node_parent: () => undefined, node_locked: () => false,
      node_frozen: () => undefined, health_report_json: () => flatSheetJson,
    })
    render(<ObjectInfoPanel {...baseProps} scene={sc} selectedIds={[{ kind: 'object', id: 1n }]} />)
    fireEvent.click(screen.getByRole('button', { name: /add thickness/i }))
    const dialog = screen.getByRole('dialog')
    hold()
    fireEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Add thickness' }))
    // The popover must still be up and say why nothing happened.
    const after = screen.queryByRole('dialog')
    expect(after, 'popover did not close silently').not.toBeNull()
    expect(namesThePlugin(after?.textContent ?? '')).toBe(true)
    expect(dialog).toBeTruthy()
  })
})

describe('document_busy (track B): Outliner and Tags reasons', () => {
  it('D10: an Outliner row exposes the busy reason (title) so a drag is not silently dead', () => {
    hold()
    const sc = makeScene({
      top_level_nodes: () => [{ kind: 'instance', id: 4n }],
      node_parent: () => undefined, sketch_ids: () => [], object_ids: () => [], sketch_island_ids: () => [],
      sketch_plane: () => undefined, instance_name: () => undefined, instance_def: () => 40n,
      is_linked: () => false, definition_usage: () => 1, instances_of: () => [4n],
      owner_definition: () => undefined, component_has_nested_members: () => false,
      component_name: () => 'Leg', component_member_objects: () => [9n],
    })
    render(<DocumentTree
      docRev={0} docGeneration={0} watertightMap={new Map<bigint, boolean>()} selectedIds={[]} activeContext={[]}
      sessionStack={[]} sessionMembers={null} onEnterContext={vi.fn()} onExitContext={vi.fn()}
      onSetContextDepth={vi.fn()} hiddenKeys={new Set<string>()} onToggleHidden={vi.fn()}
      onSetHiddenMany={vi.fn()} onReparent={vi.fn()} onSelect={vi.fn()} scene={sc} />)
    const rows = Array.from(document.querySelectorAll<HTMLElement>('[data-drop-target]'))
    expect(rows.length).toBeGreaterThan(0)
    const leg = rows.find((r) => /Leg/.test(r.textContent ?? '')) ?? rows[rows.length - 1]
    expect(namesThePlugin(reasonOf(leg))).toBe(true)
  })

  it('D24: the tag name gives the busy title (the rename cannot start, and says why)', () => {
    hold()
    const sc = makeScene({
      object_ids: () => new BigUint64Array([1n]),
      group_ids: () => new BigUint64Array(),
      instance_ids: () => new BigUint64Array(),
      node_tags: () => ['Oak'],
      tag_meta_paths: () => [] as string[],
      tag_meta_hidden: () => new Uint8Array(),
    })
    render(<TagsPanel docRev={0} hiddenTagPaths={new Set<string>()} onToggleTagPath={vi.fn()}
      onDeleteTag={vi.fn()} onRenameTag={vi.fn(() => null)} scene={sc} />)
    const name = screen.getByText('Oak')
    const holder = name.closest('[title]') as HTMLElement | null
    expect(holder, 'tag name (or its row) carries a title').not.toBeNull()
    expect(namesThePlugin(reasonOf(holder as HTMLElement))).toBe(true)
  })
})

describe('document_busy (fix round 2): an open rename is cancelled when busy begins', () => {
  it('R20: an open tag rename is cancelled, not committed or refused, when a plugin takes the document', () => {
    const sc = makeScene({
      object_ids: () => new BigUint64Array([1n]),
      group_ids: () => new BigUint64Array(),
      instance_ids: () => new BigUint64Array(),
      node_tags: () => ['Oak'],
      tag_meta_paths: () => [] as string[],
      tag_meta_hidden: () => new Uint8Array(),
    })
    const onRenameTag = vi.fn(() => null)
    render(<TagsPanel docRev={0} hiddenTagPaths={new Set<string>()} onToggleTagPath={vi.fn()}
      onDeleteTag={vi.fn()} onRenameTag={onRenameTag} scene={sc} />)
    fireEvent.doubleClick(screen.getByText('Oak'))
    const input = screen.getByLabelText('Tag name') as HTMLInputElement
    fireEvent.change(input, { target: { value: 'Birch' } })
    hold()
    expect(screen.queryByLabelText('Tag name'), 'editor is cancelled when busy begins').toBeNull()
    expect(onRenameTag).not.toHaveBeenCalled()
  })

  it('R20: an open Outliner rename is cancelled, not committed, when a plugin takes the document', () => {
    const linked = makeScene({
      top_level_nodes: () => [{ kind: 'instance', id: 4n }, { kind: 'instance', id: 5n }],
      node_parent: () => undefined, sketch_ids: () => [], object_ids: () => [], sketch_island_ids: () => [],
      sketch_plane: () => undefined, instance_name: () => undefined, instance_def: () => 40n,
      is_linked: () => true, definition_usage: () => 2, instances_of: () => [4n, 5n],
      owner_definition: () => undefined, component_has_nested_members: () => false,
      component_name: () => 'Leg', component_member_objects: () => [9n],
    })
    const onRename = vi.fn()
    render(<DocumentTree
      docRev={0} docGeneration={0} watertightMap={new Map<bigint, boolean>()} selectedIds={[]} activeContext={[]}
      sessionStack={[]} sessionMembers={null} onEnterContext={vi.fn()} onExitContext={vi.fn()}
      onSetContextDepth={vi.fn()} hiddenKeys={new Set<string>()} onToggleHidden={vi.fn()}
      onSetHiddenMany={vi.fn()} onReparent={vi.fn()} onSelect={vi.fn()} scene={linked}
      linkedActions={{ onUnlink: vi.fn(), onUnlinkAll: vi.fn(), onMakeComponent: vi.fn(), onSelectCopies: vi.fn(), onRename }} />)
    fireEvent.click(screen.getAllByTestId('outliner-copies-button')[0])
    fireEvent.click(screen.getByRole('menuitem', { name: 'Rename' }))
    const input = screen.getByTestId('outliner-row-rename') as HTMLInputElement
    fireEvent.change(input, { target: { value: 'Foot' } })
    hold()
    expect(screen.queryByTestId('outliner-row-rename'), 'editor is cancelled when busy begins').toBeNull()
    expect(onRename).not.toHaveBeenCalled()
  })
})
