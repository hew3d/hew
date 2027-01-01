/**
 * Panels while a plugin command holds the document (lost-actions D5, D10,
 * D16): writing controls are disabled with the reason, rows that select are
 * `aria-disabled` and a click pulses the busy notice, and text typed but not
 * committed stays in a read-only field until the command ends.
 *
 * Every spec renders first and takes the document second, so each one also
 * covers busy beginning while the panel is already open.
 */
import { act, fireEvent, render, screen, within } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { setBusy } from '../api/busyState'
import { expectBlockedRow, expectOff, expectPulse, hold, release } from '../test/busyKit'
import { SCENE_COPY, PROP_ALL, type SceneEntry } from '../scenes/scenesModel'
import type { ScenesController } from '../scenes/useScenesController'
import type { Scene as WasmScene } from '../wasm/loader'
import { ComponentsPanel, PurgeUnusedButton } from './ComponentsPanel'
import { ScenesAddButton, ScenesPanel, useSceneRenameState } from './ScenesPanel'
import { MaterialPalette } from './MaterialPalette'
import { TagsPanel } from './TagsPanel'
import { DocumentTree } from './DocumentTree'

vi.mock('../io/libraryStore', () => ({ libraryStore: () => ({ available: () => true }) }))

// eslint-disable-next-line @typescript-eslint/no-explicit-any
const fake = (o: Record<string, any>): WasmScene => o as unknown as WasmScene

afterEach(() => act(() => setBusy(null)))

// --------------------------------------------------------------------------
// Components
// --------------------------------------------------------------------------

describe('document_busy: Components panel', () => {
  function setup() {
    const scene = fake({
      component_ids: () => new BigUint64Array([1n]),
      component_name: () => 'Door',
      definition_usage: () => 2,
      instances_of: () => new BigUint64Array([7n]),
      render_definition_thumbnail: () => undefined,
    })
    const props = {
      scene,
      docRev: 0,
      onSelectNodes: vi.fn(),
      onRenameComponent: vi.fn(() => null),
      onDeleteComponent: vi.fn(),
    }
    render(<ComponentsPanel {...props} />)
    return props
  }

  it('the row is aria-disabled; click, Enter and Space pulse and select nothing', () => {
    const props = setup()
    const row = screen.getByTestId('components-row-name')
    hold()
    expectBlockedRow(row)
    expectPulse(() => fireEvent.click(row))
    // A row takes Enter and Space only when Tab brought the focus to it.
    fireEvent.keyDown(document.body, { key: 'Tab' })
    expectPulse(() => fireEvent.keyDown(row, { key: 'Enter' }))
    expectPulse(() => fireEvent.keyDown(row, { key: ' ' }))
    expect(props.onSelectNodes).not.toHaveBeenCalled()
  })

  it('a double-click opens no rename editor', () => {
    setup()
    hold()
    fireEvent.doubleClick(screen.getByTestId('components-row-name'))
    expect(screen.queryByRole('textbox', { name: 'Rename component Door' })).toBeNull()
  })

  it('Rename and Delete are disabled with the reason', () => {
    const props = setup()
    const rename = screen.getByRole('button', { name: 'Rename component Door' })
    const del = screen.getByRole('button', { name: 'Delete component Door' })
    hold()
    expectOff(rename)
    expectOff(del)
    fireEvent.click(rename)
    fireEvent.click(del)
    expect(screen.queryByRole('textbox', { name: 'Rename component Door' })).toBeNull()
    expect(props.onDeleteComponent).not.toHaveBeenCalled()
  })

  it('Purge Unused is disabled with the reason, and works again afterwards', () => {
    const onClick = vi.fn()
    render(<PurgeUnusedButton onClick={onClick} />)
    const purge = screen.getByRole('button')
    hold()
    expectOff(purge)
    fireEvent.click(purge)
    expect(onClick).not.toHaveBeenCalled()
    release()
    expect(purge).not.toBeDisabled()
    fireEvent.click(purge)
    expect(onClick).toHaveBeenCalledOnce()
  })

  it('an open rename keeps its text in a read-only field, commits nothing, and commits after', () => {
    const props = setup()
    fireEvent.click(screen.getByRole('button', { name: 'Rename component Door' }))
    const input = screen.getByRole('textbox', { name: 'Rename component Door' }) as HTMLInputElement
    fireEvent.change(input, { target: { value: 'Hatch' } })
    hold()
    expect(input.readOnly).toBe(true)
    fireEvent.keyDown(input, { key: 'Enter' })
    fireEvent.blur(input)
    expect(props.onRenameComponent).not.toHaveBeenCalled()
    expect(input.isConnected, 'the editor stays up').toBe(true)
    expect(input.value).toBe('Hatch')
    release()
    expect(input.readOnly).toBe(false)
    fireEvent.keyDown(input, { key: 'Enter' })
    expect(props.onRenameComponent).toHaveBeenCalledWith(1n, 'Hatch')
  })

  it('the filter box is not a document write and stays editable', () => {
    setup()
    const filter = screen.getByRole('textbox', { name: 'Filter components' }) as HTMLInputElement
    hold()
    expect(filter.readOnly || filter.disabled).toBe(false)
  })
})

// --------------------------------------------------------------------------
// Scenes
// --------------------------------------------------------------------------

const SCENES: SceneEntry[] = [
  { sid: 1, name: 'Front', description: 'old', props: PROP_ALL },
  { sid: 2, name: 'Back', description: '', props: PROP_ALL },
]
const NO_SCENES: SceneEntry[] = []

describe('document_busy: Scenes panel', () => {
  function controller(entries: SceneEntry[]) {
    return {
      entries,
      activeSid: entries.length > 0 ? 1 : null,
      drift: null,
      activeDrifted: entries.length > 0,
      thumbnails: new Map<number, string>(),
      add: vi.fn(() => null),
      rename: vi.fn(() => null),
      activate: vi.fn(),
      update: vi.fn(),
      remove: vi.fn(),
      moveUp: vi.fn(),
      moveDown: vi.fn(),
      refreshThumbnail: vi.fn(),
      refreshDrift: vi.fn(),
      setProps: vi.fn(),
      setDescription: vi.fn(),
      setTransition: vi.fn(),
      setDelay: vi.fn(),
    }
  }
  function Harness({ scenes }: { scenes: ScenesController }) {
    const rename = useSceneRenameState(scenes)
    return (
      <>
        <ScenesAddButton rename={rename} />
        <ScenesPanel scenes={scenes} rename={rename} />
      </>
    )
  }
  function setup(entries: SceneEntry[] = SCENES) {
    const c = controller(entries)
    render(<Harness scenes={c as unknown as ScenesController} />)
    return c
  }
  const rows = () => screen.getAllByTestId('scene-row')
  const expandFirst = () => fireEvent.click(screen.getAllByRole('button', { name: 'Expand Scene details' })[0])

  it('a Scene row is aria-disabled; click, Enter and Space pulse and activate nothing', () => {
    const c = setup()
    hold()
    const row = rows()[1]
    expectBlockedRow(row)
    expectPulse(() => fireEvent.click(row))
    // A row takes Enter and Space only when Tab brought the focus to it.
    fireEvent.keyDown(document.body, { key: 'Tab' })
    expectPulse(() => fireEvent.keyDown(row, { key: 'Enter' }))
    expectPulse(() => fireEvent.keyDown(row, { key: ' ' }))
    expect(c.activate).not.toHaveBeenCalled()
  })

  it('neither F2 nor a double-click starts a rename', () => {
    setup()
    hold()
    fireEvent.keyDown(rows()[0], { key: 'F2' })
    fireEvent.doubleClick(screen.getByText('Front'))
    expect(screen.queryByRole('textbox', { name: 'Scene name' })).toBeNull()
  })

  it('Add Scene and Update are disabled with the reason', () => {
    const c = setup()
    const add = screen.getByRole('button', { name: 'Add Scene' })
    const update = screen.getByRole('button', { name: SCENE_COPY.updateTooltip })
    hold()
    expectOff(add)
    expectOff(update)
    fireEvent.click(add)
    fireEvent.click(update)
    expect(c.add).not.toHaveBeenCalled()
    expect(c.update).not.toHaveBeenCalled()
  })

  it('the empty state Add Scene buttons are disabled with the reason', () => {
    const c = setup(NO_SCENES)
    const buttons = screen.getAllByRole('button', { name: 'Add Scene' })
    expect(buttons).toHaveLength(2)
    hold()
    for (const b of buttons) {
      expectOff(b)
      fireEvent.click(b)
    }
    expect(c.add).not.toHaveBeenCalled()
  })

  it('the open details: checkboxes, Move and Delete are disabled with the reason; collapse is not', () => {
    const c = setup()
    expandFirst()
    const boxes = screen.getAllByRole('checkbox')
    const up = screen.getByRole('button', { name: 'Move Up' })
    const down = screen.getByRole('button', { name: 'Move Down' })
    const del = screen.getByRole('button', { name: 'Delete' })
    hold()
    for (const box of boxes) {
      expectOff(box)
      fireEvent.click(box)
    }
    // Move Up is off for its own reason too (first row): busy wins (D10).
    expectOff(up)
    expectOff(down)
    expectOff(del)
    fireEvent.click(down)
    fireEvent.click(del)
    expect(screen.queryByRole('dialog')).toBeNull()
    expect(c.setProps).not.toHaveBeenCalled()
    expect(c.moveDown).not.toHaveBeenCalled()
    expect(screen.getByRole('button', { name: 'Collapse Scene details' })).not.toBeDisabled()
  })

  it('an uncommitted description stays in a read-only field and is committed only after', () => {
    const c = setup()
    expandFirst()
    const text = screen.getByRole('textbox', { name: 'Scene description' }) as HTMLTextAreaElement
    fireEvent.focus(text)
    fireEvent.change(text, { target: { value: 'typed' } })
    hold()
    expect(text.readOnly).toBe(true)
    fireEvent.blur(text)
    expect(c.setDescription).not.toHaveBeenCalled()
    expect(text.value).toBe('typed')
    release()
    expect(text.readOnly).toBe(false)
    expect(text.value).toBe('typed')
    fireEvent.focus(text)
    fireEvent.blur(text)
    expect(c.setDescription).toHaveBeenCalledWith(1, 'typed')
  })

  it.each([
    ['Transition (s)', 'setTransition'],
    ['Delay (s)', 'setDelay'],
  ] as const)('an uncommitted %s stays in a read-only field through blur and Enter', (label, spy) => {
    const c = setup()
    expandFirst()
    const field = screen.getByLabelText(label) as HTMLInputElement
    fireEvent.focus(field)
    fireEvent.change(field, { target: { value: '3' } })
    hold()
    expect(field.readOnly).toBe(true)
    fireEvent.keyDown(field, { key: 'Enter' })
    fireEvent.blur(field)
    expect(c[spy]).not.toHaveBeenCalled()
    expect(field.value).toBe('3')
    release()
    expect(field.value).toBe('3')
    fireEvent.focus(field)
    fireEvent.blur(field)
    expect(c[spy]).toHaveBeenCalledWith(1, 3)
  })

  it('an open rename keeps its text read-only through blur and Enter, and commits after', () => {
    const c = setup()
    fireEvent.doubleClick(screen.getByText('Front'))
    const input = screen.getByRole('textbox', { name: 'Scene name' }) as HTMLInputElement
    fireEvent.change(input, { target: { value: 'Side' } })
    hold()
    expect(input.readOnly).toBe(true)
    fireEvent.keyDown(input, { key: 'Enter' })
    // The notice's Cancel button takes focus: the typed name must survive.
    fireEvent.blur(input)
    expect(c.rename).not.toHaveBeenCalled()
    expect(input.isConnected, 'the editor stays up').toBe(true)
    expect(input.value).toBe('Side')
    release()
    fireEvent.keyDown(input, { key: 'Enter' })
    expect(c.rename).toHaveBeenCalledWith(1, 'Side')
  })

  it('an open delete confirmation: Delete is disabled with the reason and its shortcut does nothing', () => {
    const c = setup()
    expandFirst()
    fireEvent.click(screen.getByRole('button', { name: 'Delete' }))
    const dialog = screen.getByRole('dialog')
    hold()
    const confirm = within(dialog).getByRole('button', { name: 'Delete' })
    expectOff(confirm)
    fireEvent.click(confirm)
    fireEvent.keyDown(document, { key: 'Delete', ctrlKey: true })
    expect(c.remove).not.toHaveBeenCalled()
    fireEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }))
    expect(screen.queryByRole('dialog')).toBeNull()
  })
})

// --------------------------------------------------------------------------
// Materials
// --------------------------------------------------------------------------

describe('document_busy: Material palette', () => {
  function setup() {
    const info = (name: string) => ({
      name: () => name,
      r: () => 10,
      g: () => 20,
      b: () => 30,
      a: () => 255,
      metallic: () => 0,
      roughness: () => 1,
      has_texture: () => false,
    })
    const scene = {
      material_ids: () => new BigUint64Array([1n, 2n]),
      material_info: (id: bigint) => info(id === 1n ? 'Oak' : 'Pine'),
      material_texture_bytes: () => undefined,
      add_material: vi.fn(() => 3n),
      add_texture_material: vi.fn(() => 4n),
      set_material_alpha: vi.fn(),
      set_material_pbr: vi.fn(),
    }
    const props = {
      docRev: 0,
      currentMaterialId: 1n,
      onSelectMaterial: vi.fn(),
      onMaterialCreated: vi.fn(),
      onDocumentChanged: vi.fn(),
      onAlphaCommitted: vi.fn(),
      onSaveToLibrary: vi.fn(),
      onRenameMaterial: vi.fn(() => null),
      onDeleteMaterial: vi.fn(),
    }
    const utils = render(<MaterialPalette {...props} scene={fake(scene)} />)
    return { ...utils, scene, props }
  }

  it('swatches (they arm Paint) are aria-disabled; a click pulses and selects nothing', () => {
    const { props } = setup()
    const pine = screen.getByTitle('Pine')
    const plain = screen.getByTitle('Default (unpainted)')
    hold()
    expectBlockedRow(pine)
    expectBlockedRow(plain)
    expectPulse(() => fireEvent.click(pine))
    expectPulse(() => fireEvent.click(plain))
    expect(props.onSelectMaterial).not.toHaveBeenCalled()
  })

  it('two quick clicks or a double-click open no rename editor', () => {
    setup()
    hold()
    const name = screen.getByText('Pine')
    fireEvent.click(name)
    fireEvent.click(name)
    fireEvent.doubleClick(name)
    expect(screen.queryByRole('textbox', { name: 'Rename material Pine' })).toBeNull()
  })

  it('Rename, Delete and Save to Library are disabled with the reason', () => {
    const { props } = setup()
    const buttons = [
      screen.getByRole('button', { name: 'Rename material Oak' }),
      screen.getByRole('button', { name: 'Delete material Oak' }),
      screen.getByRole('button', { name: 'Save to Library' }),
    ]
    hold()
    for (const b of buttons) {
      expectOff(b)
      fireEvent.click(b)
    }
    expect(props.onDeleteMaterial).not.toHaveBeenCalled()
    expect(props.onSaveToLibrary).not.toHaveBeenCalled()
  })

  it('Opacity, Metallic and Roughness are disabled with the reason', () => {
    setup()
    const sliders = screen.getAllByRole('slider')
    expect(sliders).toHaveLength(3)
    hold()
    for (const s of sliders) expectOff(s)
  })

  it.each([0, 1, 2])('a drag of slider %i under way when busy begins never writes, even on unmount', (i) => {
    const { scene, props, unmount } = setup()
    const slider = screen.getAllByRole('slider')[i]
    fireEvent.change(slider, { target: { value: '40' } })
    hold()
    fireEvent.pointerUp(slider)
    fireEvent.keyUp(slider, { key: 'ArrowLeft' })
    fireEvent.blur(slider)
    unmount()
    expect(scene.set_material_alpha).not.toHaveBeenCalled()
    expect(scene.set_material_pbr).not.toHaveBeenCalled()
    expect(props.onAlphaCommitted).not.toHaveBeenCalled()
  })

  it('Add color: the typed name stays read-only, the button is disabled, Enter adds nothing', () => {
    const { scene } = setup()
    fireEvent.click(screen.getByRole('button', { name: 'Add color' }))
    const name = screen.getByPlaceholderText('Name…') as HTMLInputElement
    fireEvent.change(name, { target: { value: 'Teal' } })
    fireEvent.change(screen.getByLabelText('Choose color'), { target: { value: '#008080' } })
    const add = screen.getByRole('button', { name: '+ Add color' })
    hold()
    expect(name.readOnly).toBe(true)
    expect(name.value).toBe('Teal')
    expectOff(add)
    fireEvent.click(add)
    fireEvent.keyDown(name, { key: 'Enter' })
    expect(scene.add_material).not.toHaveBeenCalled()
    release()
    expect(name.readOnly).toBe(false)
    fireEvent.click(add)
    expect(scene.add_material).toHaveBeenCalledWith('Teal', 0, 128, 128, 255)
  })

  it('Add texture: typed fields stay read-only and the button is disabled', async () => {
    const { scene } = setup()
    fireEvent.click(screen.getByRole('button', { name: 'Add texture' }))
    const name = screen.getByPlaceholderText('Name…') as HTMLInputElement
    const width = screen.getByRole('textbox', { name: 'Texture width' }) as HTMLInputElement
    const height = screen.getByRole('textbox', { name: 'Texture height' }) as HTMLInputElement
    fireEvent.change(name, { target: { value: 'Brick' } })
    fireEvent.change(width, { target: { value: '2' } })
    const file = new File([new Uint8Array([1])], 'brick.png', { type: 'image/png' })
    fireEvent.change(document.querySelector('input[type="file"]')!, { target: { files: [file] } })
    const add = screen.getByRole('button', { name: '+ Add texture' })
    hold()
    for (const field of [name, width, height]) expect(field.readOnly).toBe(true)
    expect(name.value).toBe('Brick')
    expect(width.value).toBe('2')
    expectOff(add)
    await act(async () => {
      fireEvent.click(add)
    })
    expect(scene.add_texture_material).not.toHaveBeenCalled()
  })

  it('an open rename keeps its text in a read-only field, commits nothing, and commits after', () => {
    const { props } = setup()
    fireEvent.click(screen.getByRole('button', { name: 'Rename material Oak' }))
    const input = screen.getByRole('textbox', { name: 'Rename material Oak' }) as HTMLInputElement
    fireEvent.change(input, { target: { value: 'Ash' } })
    hold()
    expect(input.readOnly).toBe(true)
    fireEvent.keyDown(input, { key: 'Enter' })
    fireEvent.blur(input)
    expect(props.onRenameMaterial).not.toHaveBeenCalled()
    expect(input.isConnected, 'the editor stays up').toBe(true)
    expect(input.value).toBe('Ash')
    release()
    fireEvent.keyDown(input, { key: 'Enter' })
    expect(props.onRenameMaterial).toHaveBeenCalledWith(1n, 'Ash')
  })

  it('the filter box stays editable', () => {
    setup()
    const filter = screen.getByRole('textbox', { name: 'Filter materials' }) as HTMLInputElement
    hold()
    expect(filter.readOnly || filter.disabled).toBe(false)
  })
})

// --------------------------------------------------------------------------
// Rows that select in Tags and the Outliner (writing controls are already
// covered by documentBusyPrevented.test.tsx)
// --------------------------------------------------------------------------

describe('document_busy: rows that select', () => {
  it('a Tags row is aria-disabled; a click pulses and selects nothing', () => {
    const onSelectNodes = vi.fn()
    const scene = fake({
      object_ids: () => new BigUint64Array([1n]),
      group_ids: () => new BigUint64Array(),
      instance_ids: () => new BigUint64Array(),
      node_tags: () => ['Oak'],
      tag_meta_paths: () => [] as string[],
      tag_meta_hidden: () => new Uint8Array(),
    })
    render(
      <TagsPanel docRev={0} hiddenTagPaths={new Set<string>()} onToggleTagPath={vi.fn()}
        onDeleteTag={vi.fn()} onSelectNodes={onSelectNodes} scene={scene} />,
    )
    const name = screen.getByText('Oak')
    hold()
    expectBlockedRow(name)
    expectPulse(() => fireEvent.click(name))
    expect(onSelectNodes).not.toHaveBeenCalled()
  })

  it('an Outliner row is aria-disabled; a click pulses and selects nothing', () => {
    const onSelect = vi.fn()
    const scene = fake({
      top_level_nodes: () => [{ kind: 'instance', id: 4n }],
      node_parent: () => undefined, sketch_ids: () => [], object_ids: () => [], sketch_island_ids: () => [],
      sketch_plane: () => undefined, instance_name: () => undefined, instance_def: () => 40n,
      is_linked: () => false, definition_usage: () => 1, instances_of: () => [4n],
      owner_definition: () => undefined, component_has_nested_members: () => false,
      component_name: () => 'Leg', component_member_objects: () => [9n],
      group_members: () => [], object_name: () => undefined, object_drawing_planes: () => new Float64Array(0),
    })
    render(
      <DocumentTree
        docRev={0} docGeneration={0} watertightMap={new Map<bigint, boolean>()} selectedIds={[]} activeContext={[]}
        sessionStack={[]} sessionMembers={null} onEnterContext={vi.fn()} onExitContext={vi.fn()}
        onSetContextDepth={vi.fn()} hiddenKeys={new Set<string>()} onToggleHidden={vi.fn()}
        onSetHiddenMany={vi.fn()} onReparent={vi.fn()} onSelect={onSelect} scene={scene} />,
    )
    const label = screen.getByText(/Leg/)
    hold()
    expectBlockedRow(label)
    expectPulse(() => fireEvent.click(label))
    expect(onSelect).not.toHaveBeenCalled()
  })
})
