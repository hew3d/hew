/**
 * ObjectInfoPanel — the add-tag combobox, in both places it appears (one
 * selected node, and a multi-selection). Everything is read the way a user or
 * a screen reader would: the combobox, its listbox and options,
 * `aria-expanded` and `aria-activedescendant`.
 *
 * An option is matched by its segments in order with any punctuation between
 * them, so how a nested path is drawn is left to the component.
 */
import { render, screen, fireEvent, within } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { ObjectInfoPanel } from './ObjectInfoPanel'
import type { Scene as WasmScene } from '../wasm/loader'
import type { NodeRef } from './treeModel'

const ROOF = ['Structure', 'Roof']
const FLOOR = ['Structure', 'Floor']
const WALLS = ['Walls']
const FURNITURE = ['Furniture']
const FLAT = ['Doors/Windows']
const NESTED = ['Doors', 'Windows']
const KNOWN = [FURNITURE, FLOOR, ROOF, WALLS]

const N = {
  roof: /^Structure\W+Roof$/,
  floor: /^Structure\W+Floor$/,
  walls: /^Walls$/,
  furniture: /^Furniture$/,
  doorsWindows: /^Doors\W+Windows$/,
}
const CREATE = /^Create\b/

interface SceneOptions {
  known?: string[][]
  /** Tags each node carries, by id. */
  carried?: Record<number, string[][]>
  /** Objects in the document beside the selected ones. */
  others?: number[]
}

function setup(mode: 'single' | 'multi', { known = KNOWN, carried = {}, others = [] }: SceneOptions = {}, count = mode === 'single' ? 1 : 2) {
  const ids = Array.from({ length: count }, (_v, i) => BigInt(i + 1))
  const add = vi.fn<(kind: number, id: bigint, segments: string[]) => void>()
  const addMany = vi.fn<(kinds: Uint8Array, ids: BigUint64Array, segments: string[]) => void>()
  const onTagsChanged = vi.fn()
  const own = (id: bigint) => carried[Number(id)] ?? []
  const scene = {
    top_level_nodes: () => ids.map((id) => ({ kind: 'object', id })),
    object_ids: () => new BigUint64Array([...ids, ...others.map(BigInt)]),
    group_ids: () => new BigUint64Array(),
    instance_ids: () => new BigUint64Array(),
    group_members: () => [],
    node_parent: () => undefined,
    object_name: (id: bigint) => `Obj${id}`,
    object_solid: () => true,
    object_materials: () => [],
    object_drawing_planes: () => new Float64Array(0),
    node_tags: (_k: number, id: bigint) => own(id).map((p) => p.join('/')),
    node_tag_segments: (_k: number, id: bigint) => own(id).map((p) => JSON.stringify(p)),
    tag_meta_paths: () => known.map((p) => p.join('/')),
    tag_meta_segments: () => known.map((p) => JSON.stringify(p)),
    add_node_tag: add,
    add_node_tag_many: addMany,
  } as unknown as WasmScene
  const selectedIds: NodeRef[] = ids.map((id) => ({ kind: 'object', id }))
  const view = render(
    <ObjectInfoPanel
      scene={scene}
      docRev={0}
      selectedIds={selectedIds}
      onNameChanged={vi.fn()}
      onGeometryChanged={vi.fn()}
      onTagsChanged={onTagsChanged}
      onSelectMany={vi.fn()}
    />,
  )
  const opener = mode === 'single' ? 'Add tag' : 'Add tag to all selected'
  fireEvent.click(screen.getByRole('button', { name: opener }))

  /** The segment lists added through this place's own kernel call. */
  const added = (): string[][] =>
    mode === 'single' ? add.mock.calls.map((c) => c[2]) : addMany.mock.calls.map((c) => c[2])

  return { view, add, addMany, added, onTagsChanged, opener }
}

// A native <select> (Smooth) is a combobox too; the tag field is the other one.
const queryBox = () => {
  const fields = screen.queryAllByRole('combobox').filter((el) => el.tagName !== 'SELECT')
  expect(fields.length).toBeLessThanOrEqual(1)
  return (fields[0] as HTMLInputElement | undefined) ?? null
}
const box = (): HTMLInputElement => {
  const field = queryBox()
  expect(field, 'the tag combobox').not.toBeNull()
  return field!
}
const options = () => within(screen.getByRole('listbox')).queryAllByRole('option')
const option = (name: RegExp) => within(screen.getByRole('listbox')).getByRole('option', { name })
// Screen-wide: with no rows at all there may be no listbox either.
const queryOption = (name: RegExp) => screen.queryByRole('option', { name, hidden: false })
const type = (value: string) => fireEvent.change(box(), { target: { value } })
const press = (key: string, extra: Record<string, unknown> = {}) => fireEvent.keyDown(box(), { key, ...extra })

/** The option `aria-activedescendant` points at, or null. */
function highlighted(): HTMLElement | null {
  const id = box().getAttribute('aria-activedescendant')
  if (id === null || id === '') return null
  const el = document.getElementById(id)
  expect(el, 'aria-activedescendant names an element that exists').not.toBeNull()
  expect(options()).toContain(el)
  return el
}

function expectListed(names: RegExp[]) {
  const real = options().filter((o) => !CREATE.test(o.textContent?.trim() ?? ''))
  expect(real).toHaveLength(names.length)
  for (const name of names) expect(option(name)).toBeInTheDocument()
}

const windowListeners: ((e: KeyboardEvent) => void)[] = []
function watchWindowKeys() {
  const seen = vi.fn<(key: string) => void>()
  const listener = (e: KeyboardEvent) => seen(e.key)
  window.addEventListener('keydown', listener)
  windowListeners.push(listener)
  return seen
}
afterEach(() => {
  for (const l of windowListeners.splice(0)) window.removeEventListener('keydown', l)
})

describe.each(['single', 'multi'] as const)('ObjectInfoPanel tag combobox (%s selection)', (mode) => {
  describe('tags only nodes carry', () => {
    const options_ = { known: [WALLS], carried: { 9: [ROOF, FLAT] }, others: [9] }

    it('are listed with the registered ones, and offer no Create row when typed', () => {
      const { added } = setup(mode, options_)
      expectListed([N.walls, N.roof, N.doorsWindows])
      type('Doors/Windows')
      expectListed([N.doorsWindows])
      expect(queryOption(CREATE)).toBeNull()
      press('Enter')
      expect(added()).toEqual(mode === 'single' ? [FLAT] : [FLAT])
    })
  })

  describe('the list', () => {
    it('the + button reveals a focused, expanded combobox listing every known path, none highlighted', () => {
      setup(mode)
      expect(box()).toHaveFocus()
      expect(box()).toHaveAttribute('aria-expanded', 'true')
      expectListed([N.furniture, N.floor, N.roof, N.walls])
      expect(highlighted()).toBeNull()
    })

    it.each([
      ['the start of a later segment', 'Roo', [N.roof]],
      ['a later segment in another case', 'fLOO', [N.floor]],
      ['the start of the first segment', 'Struct', [N.floor, N.roof]],
      ['the joined path', 'Structure/Ro', [N.roof]],
      ['the joined path in another case', 'STRUCTURE/ro', [N.roof]],
      ['a flat tag in another case', 'wall', [N.walls]],
    ])('filters as typed by %s', (_label, query, names) => {
      setup(mode)
      type(query)
      expectListed(names)
    })

    it('widens again when the text is cleared', () => {
      setup(mode)
      type('Roo')
      type('')
      expectListed([N.furniture, N.floor, N.roof, N.walls])
    })

    it('typing highlights nothing by itself', () => {
      setup(mode)
      type('Roo')
      expect(highlighted()).toBeNull()
    })
  })

  describe('tags already carried', () => {
    it('leaves out a tag every selected node has', () => {
      setup(mode, { carried: { 1: [ROOF, WALLS], 2: [ROOF, WALLS] } })
      expectListed([N.furniture, N.floor])
      type('Roo')
      expect(queryOption(N.roof)).not.toBeInTheDocument()
    })

    it('tells a carried flat tag from the nested one of the same spelling', () => {
      const s = setup(mode, { known: [FLAT, NESTED], carried: { 1: [FLAT], 2: [FLAT] } })
      expectListed([N.doorsWindows])
      fireEvent.mouseDown(option(N.doorsWindows))
      expect(s.added()).toEqual([NESTED])
    })
  })

  describe('picking an option', () => {
    it('mouse down adds that tag, with the default prevented', () => {
      const s = setup(mode)
      const notPrevented = fireEvent.mouseDown(option(N.roof))
      expect(notPrevented).toBe(false)
      expect(s.added()).toEqual([ROOF])
      expect(s.onTagsChanged).toHaveBeenCalledTimes(1)
    })

    it('does not also commit the typed text, through the rest of the click or a later blur', () => {
      const s = setup(mode)
      type('Roo')
      const target = option(N.roof)
      fireEvent.mouseDown(target)
      if (target.isConnected) {
        fireEvent.mouseUp(target)
        fireEvent.click(target)
      }
      const field = queryBox()
      if (field !== null) fireEvent.blur(field)
      expect(s.added()).toEqual([ROOF])
    })

    it('adds to the selection it was opened for, through that place\'s kernel call only', () => {
      const s = setup(mode)
      fireEvent.mouseDown(option(N.walls))
      expect(mode === 'single' ? s.addMany : s.add).not.toHaveBeenCalled()
      if (mode === 'multi') {
        expect(Array.from(s.addMany.mock.calls[0][1])).toEqual([1n, 2n])
      } else {
        expect(s.add.mock.calls[0][1]).toBe(1n)
      }
    })

    it('a flat tag named Doors/Windows adds that single segment', () => {
      const s = setup(mode, { known: [FLAT] })
      fireEvent.mouseDown(option(N.doorsWindows))
      expect(s.added()).toEqual([FLAT])
    })

    it('a flat tag picked by keyboard adds that single segment', () => {
      const s = setup(mode, { known: [FLAT] })
      press('ArrowDown')
      press('Enter')
      expect(s.added()).toEqual([FLAT])
    })

    it('with a flat and a nested tag of the same spelling, each option adds its own segments', () => {
      const picked: string[][] = []
      for (const index of [0, 1]) {
        const s = setup(mode, { known: [FLAT, NESTED] })
        expect(options()).toHaveLength(2)
        fireEvent.mouseDown(options()[index])
        picked.push(...s.added())
        s.view.unmount()
      }
      expect(picked).toHaveLength(2)
      expect(picked).toContainEqual(FLAT)
      expect(picked).toContainEqual(NESTED)
    })
  })

  describe('Down, Up and Enter', () => {
    it('Down and Up move the highlight through the options', () => {
      setup(mode)
      press('ArrowDown')
      expect(highlighted()).toBe(options()[0])
      press('ArrowDown')
      expect(highlighted()).toBe(options()[1])
      press('ArrowDown')
      expect(highlighted()).toBe(options()[2])
      press('ArrowUp')
      expect(highlighted()).toBe(options()[1])
    })

    it('Enter picks the highlighted tag, not the typed text', () => {
      const s = setup(mode)
      type('Roo')
      press('ArrowDown')
      expect(highlighted()).toBe(option(N.roof))
      press('Enter')
      expect(s.added()).toEqual([ROOF])
    })

    it('Enter with nothing highlighted creates the typed tag, even when it filters to an existing one', () => {
      const s = setup(mode)
      type('Wall')
      press('Enter')
      expect(s.added()).toEqual([['Wall']])
    })

    it('Enter creates a typed nested path', () => {
      const s = setup(mode)
      type('Building / Loft')
      press('Enter')
      expect(s.added()).toEqual([['Building', 'Loft']])
      expect(s.onTagsChanged).toHaveBeenCalledTimes(1)
    })

    it('Enter on empty text with no highlight does nothing', () => {
      const s = setup(mode)
      press('Enter')
      expect(s.added()).toEqual([])
      expect(s.onTagsChanged).not.toHaveBeenCalled()
      expect(box()).toBeInTheDocument()
    })

    it.each([
      ['isComposing', { isComposing: true }],
      ['keyCode 229', { keyCode: 229 }],
    ])('ignores Enter during IME composition (%s), typed text or highlight', (_label, ime) => {
      const s = setup(mode)
      type('Roo')
      press('Enter', ime)
      expect(s.added()).toEqual([])
      press('ArrowDown')
      press('Enter', ime)
      expect(s.added()).toEqual([])
      expect(box()).toHaveValue('Roo')
    })
  })

  describe('Escape', () => {
    it('closes an open list first and keeps the field and its text', () => {
      const s = setup(mode)
      const seen = watchWindowKeys()
      type('Roo')
      press('Escape')
      expect(screen.queryByRole('listbox')).not.toBeInTheDocument()
      expect(box()).toHaveAttribute('aria-expanded', 'false')
      expect(box()).toHaveValue('Roo')
      expect(s.added()).toEqual([])
      expect(seen).not.toHaveBeenCalled()
    })

    it('a second Escape, list closed, cancels the field and adds nothing', () => {
      const s = setup(mode)
      const seen = watchWindowKeys()
      type('Roo')
      press('Escape')
      press('Escape')
      expect(queryBox()).not.toBeInTheDocument()
      expect(screen.queryByRole('listbox')).not.toBeInTheDocument()
      expect(screen.getByRole('button', { name: s.opener })).toBeInTheDocument()
      expect(s.added()).toEqual([])
      expect(seen).not.toHaveBeenCalled()
    })
  })

  describe('the Create row', () => {
    it('is the last option, after the matches, when the text is no existing tag', () => {
      setup(mode)
      type('Struct')
      expect(options()).toHaveLength(3)
      expect(options()[2]).toHaveAccessibleName(/^Create\b.*Struct/)
    })

    it('is the only option for a name that matches nothing', () => {
      setup(mode)
      type('Loft')
      expect(options()).toHaveLength(1)
      expect(options()[0]).toHaveAccessibleName(/^Create\b.*Loft/)
    })

    it('appears when the text differs from a tag only in case', () => {
      setup(mode)
      type('walls')
      expect(option(CREATE)).toBeInTheDocument()
    })

    it.each([
      ['a flat tag', 'Walls'],
      ['a nested tag', 'Structure/Roof'],
      ['a nested tag typed with spaces', ' Structure / Roof '],
    ])('is absent when the text reads as %s that exists', (_label, text) => {
      setup(mode)
      type(text)
      expect(queryOption(CREATE)).not.toBeInTheDocument()
    })

    it.each([
      ['only the flat tag', [FLAT]],
      ['only the nested tag', [NESTED]],
      ['both', [FLAT, NESTED]],
    ])('is absent for "Doors/Windows" when %s exists', (_label, known) => {
      setup(mode, { known })
      type('Doors/Windows')
      expect(queryOption(CREATE)).not.toBeInTheDocument()
    })

    it('is absent for an existing tag that is left out because the selection has it', () => {
      setup(mode, { carried: { 1: [WALLS], 2: [WALLS] } })
      type('Walls')
      expect(screen.queryByRole('option', { name: CREATE })).not.toBeInTheDocument()
    })

    it('mouse down on it creates the typed tag once, with the default prevented', () => {
      const s = setup(mode)
      type('Building/Loft')
      expect(fireEvent.mouseDown(option(CREATE))).toBe(false)
      const field = queryBox()
      if (field !== null) fireEvent.blur(field)
      expect(s.added()).toEqual([['Building', 'Loft']])
    })

    it('Enter with it highlighted creates the typed tag', () => {
      const s = setup(mode)
      type('Loft')
      press('ArrowDown')
      expect(highlighted()).toBe(option(CREATE))
      press('Enter')
      expect(s.added()).toEqual([['Loft']])
    })
  })

  describe('blur', () => {
    it('commits typed text', () => {
      const s = setup(mode)
      type('Roo')
      fireEvent.blur(box())
      expect(s.added()).toEqual([['Roo']])
      expect(s.onTagsChanged).toHaveBeenCalledTimes(1)
    })

    it('with empty text closes the field and adds nothing', () => {
      const s = setup(mode)
      fireEvent.blur(box())
      expect(queryBox()).not.toBeInTheDocument()
      expect(s.added()).toEqual([])
    })
  })
})

describe('ObjectInfoPanel tag combobox — which tags a multi-selection leaves out', () => {
  it('lists a tag only some of the selected nodes have, and omits the shared one', () => {
    setup('multi', { carried: { 1: [WALLS, ROOF], 2: [WALLS] } })
    expectListed([N.furniture, N.floor, N.roof])
  })

  it('lists a tag that all but one of three nodes have', () => {
    setup('multi', { carried: { 1: [ROOF], 2: [ROOF], 3: [] } }, 3)
    expectListed([N.furniture, N.floor, N.roof, N.walls])
  })

  it('adds a partly carried tag to the whole selection', () => {
    const s = setup('multi', { carried: { 1: [ROOF] } })
    fireEvent.mouseDown(option(N.roof))
    expect(s.added()).toEqual([ROOF])
    expect(Array.from(s.addMany.mock.calls[0][1])).toEqual([1n, 2n])
  })
})
