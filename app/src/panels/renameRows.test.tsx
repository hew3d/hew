/**
 * The Rename chord on a focused row (docs/design/v16/working-in-a-model.md,
 * decisions 26 to 29), in the Scenes, Components, Tags and Materials panels.
 */
import { useState } from 'react'
import { act, fireEvent, render, screen, within } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { setBusy } from '../api/busyState'
import { resetAllChords, setChords } from '../keymap/keymap'
import { PROP_ALL, type SceneEntry } from '../scenes/scenesModel'
import type { ScenesController } from '../scenes/useScenesController'
import { expectPulse, hold } from '../test/busyKit'
import { MATERIAL_SENTINEL } from '../tools/PaintTool'
import type { Scene as WasmScene } from '../wasm/loader'
import { ComponentsPanel } from './ComponentsPanel'
import { MaterialPalette } from './MaterialPalette'
import { ScenesPanel, useSceneRenameState } from './ScenesPanel'
import { TagsPanel } from './TagsPanel'

vi.mock('../io/libraryStore', () => ({ libraryStore: () => ({ available: () => true }) }))

const RENAME = 'edit-rename'

// eslint-disable-next-line @typescript-eslint/no-explicit-any
const fake = (o: Record<string, any>): WasmScene => o as unknown as WasmScene

const atWindow = vi.fn()
const listen = () => {
  atWindow.mockClear()
  window.addEventListener('keydown', atWindow)
}

afterEach(() => {
  window.removeEventListener('keydown', atWindow)
  act(() => setBusy(null))
  act(() => resetAllChords())
  vi.restoreAllMocks()
})

/** The focus reaches `el` from the keyboard: a Tab press, then the focus. */
function tabTo(el: HTMLElement, shiftKey = false): void {
  fireEvent.keyDown(document.body, { key: 'Tab', shiftKey })
  act(() => el.focus())
}

/** The focus reaches a row from the pointer: a press, then the click. */
function pointerClick(el: Element): void {
  fireEvent.pointerDown(el)
  fireEvent.click(el, { detail: 1 })
}

/** Presses `key` on `el`: the row took it for itself (default prevented, and
 *  the window, where the command dispatcher listens, never saw it). */
function expectKept(el: Element, key: string): void {
  listen()
  let notPrevented = true
  act(() => { notPrevented = fireEvent.keyDown(el, { key }) })
  expect(notPrevented, `${key}: default prevented`).toBe(false)
  expect(atWindow, `${key}: propagation stopped`).not.toHaveBeenCalled()
}

/** Presses `key` on `el`: the row leaves it alone. */
function expectPassed(el: Element, key: string, init: object = {}): void {
  listen()
  let notPrevented = false
  act(() => { notPrevented = fireEvent.keyDown(el, { key, ...init }) })
  expect(notPrevented, `${key}: default not prevented`).toBe(true)
  expect(atWindow, `${key}: reaches the window`).toHaveBeenCalledTimes(1)
}

// --------------------------------------------------------------------------
// Scenes
// --------------------------------------------------------------------------

function setupScenes() {
  const entries: SceneEntry[] = [{ sid: 1, name: 'Front', description: '', props: PROP_ALL }]
  const controller = {
    entries,
    activeSid: null,
    drift: null,
    activeDrifted: false,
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
  function Host() {
    const scenes = controller as unknown as ScenesController
    const rename = useSceneRenameState(scenes)
    return <ScenesPanel scenes={scenes} rename={rename} />
  }
  render(<Host />)
  return { controller, row: () => screen.getByRole('button', { name: 'Scene Front' }) }
}
const sceneEditor = () => screen.queryByRole('textbox', { name: 'Scene name' })

describe('Rename chord: a Scene row', () => {
  it('F2 starts the row rename and keeps the key', () => {
    const { row } = setupScenes()
    expectKept(row(), 'F2')
    expect(sceneEditor()).not.toBeNull()
  })

  it('follows the rebound chord, and F2 no longer renames', () => {
    const { row } = setupScenes()
    act(() => setChords(RENAME, ['J']))
    expectPassed(row(), 'F2')
    expect(sceneEditor()).toBeNull()
    expectKept(row(), 'j')
    expect(sceneEditor()).not.toBeNull()
  })

  it('does not answer the key with a modifier it was not bound with', () => {
    const { row } = setupScenes()
    expectPassed(row(), 'F2', { shiftKey: true })
    expect(sceneEditor()).toBeNull()
  })

  it('pulses the busy notice while busy and opens nothing', () => {
    const { row } = setupScenes()
    hold()
    expectPulse(() => expectKept(row(), 'F2'))
    expect(sceneEditor()).toBeNull()
  })

  it.each(['Enter', ' '])('%j after Tab activates the Scene and does not travel on', (key) => {
    const { controller, row } = setupScenes()
    tabTo(row())
    expectKept(row(), key)
    expect(controller.activate).toHaveBeenCalledWith(1)
    expect(sceneEditor()).toBeNull()
  })

  it.each(['Enter', ' '])('%j after a click on the row is left to the window', (key) => {
    const { controller, row } = setupScenes()
    tabTo(row())
    pointerClick(row())
    expectPassed(document.activeElement!, key)
    expect(controller.activate).toHaveBeenCalledTimes(1)
  })

  it('F2 renames whether a click or Tab brought the focus', () => {
    const { row } = setupScenes()
    pointerClick(row())
    expectKept(row(), 'F2')
    expect(sceneEditor()).not.toBeNull()
  })
})

// --------------------------------------------------------------------------
// Components
// --------------------------------------------------------------------------

function setupComponents() {
  const scene = fake({
    component_ids: () => new BigUint64Array([1n]),
    component_name: () => 'Door',
    definition_usage: () => 1,
    instances_of: () => new BigUint64Array([7n]),
    render_definition_thumbnail: () => undefined,
  })
  const onSelectNodes = vi.fn()
  render(
    <ComponentsPanel
      scene={scene}
      docRev={0}
      onSelectNodes={onSelectNodes}
      onRenameComponent={vi.fn(() => null)}
      onDeleteComponent={vi.fn()}
    />,
  )
  return { onSelectNodes, name: () => screen.getByTestId('components-row-name') }
}
const componentEditor = () => screen.queryByRole('textbox', { name: 'Rename component Door' })

describe('Rename chord: a Components row', () => {
  it('F2 starts the row rename and keeps the key', () => {
    const { name } = setupComponents()
    expectKept(name(), 'F2')
    expect(componentEditor()).not.toBeNull()
  })

  it('follows the rebound chord', () => {
    const { name } = setupComponents()
    act(() => setChords(RENAME, ['J']))
    expectPassed(name(), 'F2')
    expect(componentEditor()).toBeNull()
    expectKept(name(), 'j')
    expect(componentEditor()).not.toBeNull()
  })

  it('pulses the busy notice while busy and opens nothing', () => {
    const { name } = setupComponents()
    hold()
    expectPulse(() => expectKept(name(), 'F2'))
    expect(componentEditor()).toBeNull()
  })

  it.each(['Enter', ' '])('%j after Tab selects the instances and does not travel on', (key) => {
    const { onSelectNodes, name } = setupComponents()
    tabTo(name(), true)
    expectKept(name(), key)
    expect(onSelectNodes).toHaveBeenCalledTimes(1)
    expect(componentEditor()).toBeNull()
  })

  it.each(['Enter', ' '])('%j after a click on the name is left to the window', (key) => {
    const { onSelectNodes, name } = setupComponents()
    tabTo(name())
    pointerClick(name())
    expectPassed(name(), key)
    expect(onSelectNodes).toHaveBeenCalledTimes(1)
  })

  it('F2 renames after a click on the name', () => {
    const { name } = setupComponents()
    pointerClick(name())
    expectKept(name(), 'F2')
    expect(componentEditor()).not.toBeNull()
  })
})

// --------------------------------------------------------------------------
// Tags
// --------------------------------------------------------------------------

/** Two tags, each on one object; a rename rewrites them and bumps the
 *  document revision, as App does. */
function setupTags() {
  const tags: Record<string, string> = { '1': 'Alpha', '2': 'Beta' }
  const scene = fake({
    object_ids: () => new BigUint64Array([1n, 2n]),
    group_ids: () => new BigUint64Array(),
    instance_ids: () => new BigUint64Array(),
    node_tags: (_kind: number, id: bigint) => [tags[String(id)]],
    tag_meta_paths: () => [] as string[],
    tag_meta_hidden: () => new Uint8Array(),
  })
  const onSelectNodes = vi.fn()
  function Host() {
    const [docRev, setDocRev] = useState(0)
    return (
      <TagsPanel
        scene={scene}
        docRev={docRev}
        hiddenTagPaths={new Set<string>()}
        onToggleTagPath={vi.fn()}
        onDeleteTag={vi.fn()}
        onSelectNodes={onSelectNodes}
        onRenameTag={(path, segment) => {
          for (const id of Object.keys(tags)) if (tags[id] === path[0]) tags[id] = segment
          setDocRev((r) => r + 1)
          return null
        }}
      />
    )
  }
  render(<Host />)
  const row = (tag: string) => screen.getByRole('button', { name: tag }).closest('[data-testid="tag-row"]') as HTMLElement
  return { onSelectNodes, row, name: (tag: string) => screen.getByRole('button', { name: tag }) }
}
const tagEditor = () => screen.queryByRole('textbox', { name: 'Tag name' })

describe('Rename chord: a Tag row', () => {
  it('the name is focusable', () => {
    const { name } = setupTags()
    expect(name('Alpha')).toHaveAttribute('tabindex', '0')
  })

  it('F2 on the name starts the row rename and keeps the key', () => {
    const { name } = setupTags()
    expectKept(name('Alpha'), 'F2')
    expect(screen.getAllByRole('textbox', { name: 'Tag name' })).toHaveLength(1)
    expect(tagEditor()).toHaveValue('Alpha')
  })

  it.each(['Hide tagged objects', 'delete'])('F2 with focus on the row’s %s button renames the row', (which) => {
    const { row } = setupTags()
    const button = which === 'delete'
      ? within(row('Beta')).getByRole('button', { name: 'Delete tag Beta' })
      : within(row('Beta')).getByTitle(which)
    expectKept(button, 'F2')
    expect(tagEditor()).toHaveValue('Beta')
  })

  it('follows the rebound chord', () => {
    const { name } = setupTags()
    act(() => setChords(RENAME, ['J']))
    expectPassed(name('Alpha'), 'F2')
    expect(tagEditor()).toBeNull()
    expectKept(name('Alpha'), 'j')
    expect(tagEditor()).not.toBeNull()
  })

  it('pulses the busy notice while busy and opens nothing', () => {
    const { name } = setupTags()
    hold()
    expectPulse(() => expectKept(name('Alpha'), 'F2'))
    expect(tagEditor()).toBeNull()
  })

  it('a click anywhere in the row focuses its name and still selects', () => {
    const { row, name, onSelectNodes } = setupTags()
    fireEvent.click(row('Beta'))
    expect(document.activeElement).toBe(name('Beta'))
    expect(onSelectNodes).toHaveBeenCalledWith([{ kind: 'object', id: 2n }])
  })

  it.each(['Enter', ' '])('%j on a tabbed-to name selects the items, and a second press never renames', (key) => {
    const now = vi.spyOn(Date, 'now').mockReturnValue(1_000)
    const { name, onSelectNodes } = setupTags()
    tabTo(name('Alpha'))
    expectKept(name('Alpha'), key)
    expect(onSelectNodes).toHaveBeenLastCalledWith([{ kind: 'object', id: 1n }])
    now.mockReturnValue(2_000)
    expectKept(name('Alpha'), key)
    expect(onSelectNodes).toHaveBeenCalledTimes(2)
    expect(tagEditor()).toBeNull()
  })

  it.each(['Enter', ' '])('%j after a click on the row is left to the window', (key) => {
    const { row, name, onSelectNodes } = setupTags()
    tabTo(name('Beta'))
    pointerClick(row('Beta'))
    expectPassed(document.activeElement!, key)
    expect(document.activeElement).toBe(name('Beta'))
    expect(onSelectNodes).toHaveBeenCalledTimes(1)
  })

  it('Enter after a click, F2 and a rename ended with Enter is still left to the window', () => {
    const { row, name } = setupTags()
    pointerClick(row('Beta'))
    expectKept(name('Beta'), 'F2')
    fireEvent.keyDown(tagEditor()!, { key: 'Enter' })
    expectPassed(name('Beta'), 'Enter')
    expectKept(name('Beta'), 'F2')
  })

  it('Enter on the eye button is left to the button', () => {
    const { row, onSelectNodes } = setupTags()
    let notPrevented = false
    act(() => { notPrevented = fireEvent.keyDown(within(row('Alpha')).getByTitle('Hide tagged objects'), { key: 'Enter' }) })
    expect(notPrevented).toBe(true)
    expect(onSelectNodes).not.toHaveBeenCalled()
  })

  it.each([/Hide tagged objects/, /Delete tag/])('%s worked from the keyboard keeps the focus; a pointer click moves it to the name', (title) => {
    const { row, name } = setupTags()
    const button = within(row('Alpha')).getByTitle(title)
    act(() => button.focus())
    fireEvent.click(button)
    expect(document.activeElement).toBe(button)
    fireEvent.click(button, { detail: 1 })
    expect(document.activeElement).toBe(name('Alpha'))
  })

  it('a committed rename gives the renamed row’s name the focus, after the list re-sorts', () => {
    const { name } = setupTags()
    act(() => name('Alpha').focus())
    fireEvent.keyDown(name('Alpha'), { key: 'F2' })
    fireEvent.change(tagEditor()!, { target: { value: 'Zulu' } })
    fireEvent.keyDown(tagEditor()!, { key: 'Enter' })
    expect(tagEditor()).toBeNull()
    expect(document.activeElement).toBe(name('Zulu'))
    // The chord opens it again.
    expectKept(document.activeElement!, 'F2')
    expect(tagEditor()).toHaveValue('Zulu')
  })

  it.each([['Escape'], ['Enter']])('%s with the name unchanged gives the name the focus', (key) => {
    const { name } = setupTags()
    fireEvent.keyDown(name('Beta'), { key: 'F2' })
    fireEvent.keyDown(tagEditor()!, { key })
    expect(tagEditor()).toBeNull()
    expect(document.activeElement).toBe(name('Beta'))
  })
})

// --------------------------------------------------------------------------
// Materials
// --------------------------------------------------------------------------

function setupMaterials() {
  const names: Record<string, string> = { '1': 'Ash', '2': 'Oak' }
  const scene = fake({
    material_ids: () => new BigUint64Array([1n, 2n]),
    material_info: (id: bigint) => ({
      name: () => names[String(id)],
      r: () => 1,
      g: () => 2,
      b: () => 3,
      a: () => 255,
      metallic: () => 0,
      roughness: () => 1,
      has_texture: () => false,
      has_pbr: () => false,
    }),
    material_texture_bytes: () => undefined,
  })
  const onSelectMaterial = vi.fn()
  function Host() {
    const [docRev, setDocRev] = useState(0)
    return (
      <MaterialPalette
        scene={scene}
        docRev={docRev}
        currentMaterialId={MATERIAL_SENTINEL}
        onSelectMaterial={onSelectMaterial}
        onMaterialCreated={vi.fn()}
        onDocumentChanged={vi.fn()}
        onAlphaCommitted={vi.fn()}
        onDeleteMaterial={vi.fn()}
        onRenameMaterial={(id, name) => {
          names[String(id)] = name
          setDocRev((r) => r + 1)
          return null
        }}
      />
    )
  }
  render(<Host />)
  return { onSelectMaterial, name: (m: string) => screen.getByRole('button', { name: m }) }
}
const materialEditor = (m: string) => screen.queryByRole('textbox', { name: `Rename material ${m}` })

describe('Rename chord: a Material row', () => {
  it('the name is focusable', () => {
    const { name } = setupMaterials()
    expect(name('Oak')).toHaveAttribute('tabindex', '0')
  })

  it('F2 on the name starts the row rename and keeps the key', () => {
    const { name } = setupMaterials()
    expectKept(name('Oak'), 'F2')
    expect(materialEditor('Oak')).not.toBeNull()
  })

  it.each(['Rename material Oak', 'Delete material Oak'])('F2 with focus on “%s” renames the row', (label) => {
    setupMaterials()
    expectKept(screen.getByRole('button', { name: label }), 'F2')
    expect(materialEditor('Oak')).not.toBeNull()
  })

  it('follows the rebound chord', () => {
    const { name } = setupMaterials()
    act(() => setChords(RENAME, ['J']))
    expectPassed(name('Oak'), 'F2')
    expect(materialEditor('Oak')).toBeNull()
    expectKept(name('Oak'), 'j')
    expect(materialEditor('Oak')).not.toBeNull()
  })

  it('pulses the busy notice while busy and opens nothing', () => {
    const { name } = setupMaterials()
    hold()
    expectPulse(() => expectKept(name('Oak'), 'F2'))
    expect(materialEditor('Oak')).toBeNull()
  })

  it('a click on the swatch focuses the name and still picks the material', () => {
    const { name, onSelectMaterial } = setupMaterials()
    fireEvent.click(screen.getByTitle('Oak'))
    expect(document.activeElement).toBe(name('Oak'))
    expect(onSelectMaterial).toHaveBeenCalledWith(2n)
  })

  it.each(['Enter', ' '])('%j after a click on the swatch is left to the window', (key) => {
    const { name, onSelectMaterial } = setupMaterials()
    tabTo(name('Oak'))
    pointerClick(screen.getByTitle('Oak'))
    expectPassed(document.activeElement!, key)
    expect(document.activeElement).toBe(name('Oak'))
    expect(onSelectMaterial).toHaveBeenCalledTimes(1)
  })

  it('F2 renames after a click on the swatch', () => {
    const { name } = setupMaterials()
    pointerClick(screen.getByTitle('Oak'))
    expectKept(name('Oak'), 'F2')
    expect(materialEditor('Oak')).not.toBeNull()
  })

  it('Delete worked from the keyboard keeps the focus; a pointer click moves it to the name', () => {
    const { name } = setupMaterials()
    const button = screen.getByRole('button', { name: 'Delete material Oak' })
    act(() => button.focus())
    fireEvent.click(button)
    expect(document.activeElement).toBe(button)
    fireEvent.click(button, { detail: 1 })
    expect(document.activeElement).toBe(name('Oak'))
  })

  it.each(['Enter', ' '])('%j on a tabbed-to name picks the material, and a quick second press never renames', (key) => {
    const { name, onSelectMaterial } = setupMaterials()
    tabTo(name('Oak'))
    expectKept(name('Oak'), key)
    expectKept(name('Oak'), key)
    expect(onSelectMaterial.mock.calls).toEqual([[2n], [2n]])
    expect(materialEditor('Oak')).toBeNull()
  })

  it('a committed rename gives the renamed row’s name the focus, after the list re-sorts', () => {
    const { name } = setupMaterials()
    fireEvent.keyDown(name('Ash'), { key: 'F2' })
    fireEvent.change(materialEditor('Ash')!, { target: { value: 'Zebrawood' } })
    fireEvent.keyDown(materialEditor('Ash')!, { key: 'Enter' })
    expect(materialEditor('Ash')).toBeNull()
    expect(document.activeElement).toBe(name('Zebrawood'))
  })

  it.each([['Escape'], ['Enter']])('%s with the name unchanged gives the name the focus', (key) => {
    const { name } = setupMaterials()
    fireEvent.keyDown(name('Oak'), { key: 'F2' })
    fireEvent.keyDown(materialEditor('Oak')!, { key })
    expect(materialEditor('Oak')).toBeNull()
    expect(document.activeElement).toBe(name('Oak'))
  })

  it('the Default row leaves the chord to the command', () => {
    setupMaterials()
    expectPassed(screen.getByText('Default'), 'F2')
    expect(screen.queryByRole('textbox', { name: /^Rename material/ })).toBeNull()
  })
})
