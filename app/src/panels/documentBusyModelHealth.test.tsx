/**
 * Model Health while a plugin command holds the document (lost-actions D5,
 * D10, D16, D17): issue rows are `aria-disabled` and a click pulses, every
 * repair control is disabled with the reason, and nothing reaches the kernel.
 *
 * Every spec renders (and selects) first and takes the document second.
 */
import { act, fireEvent, render, screen, within } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { getBusyPulse, setBusy, setOpenHold } from '../api/busyState'
import { expectBlockedRow, expectOff, expectPulse, flushTimers, hold, release } from '../test/busyKit'
import { taggedDispatch } from '../test/taggedDispatch'
import type { Scene as WasmScene } from '../wasm/loader'
import { ModelHealthPanel } from './ModelHealthPanel'

vi.mock('./objectBounds', () => ({
  worldBoundsForSelection: vi.fn(() => ({ min: [0, 0, 0], max: [2, 2, 2] })),
}))

afterEach(() => act(() => {
  setBusy(null)
  setOpenHold(false)
}))

const RIM = { role: 'outer', planar: true, closed: true, cappable: true, perimeter: 4, extent: 1, edges: 4 }
function row(over: Record<string, unknown>): Record<string, unknown> {
  return {
    object: '1', name: 'Roof', definition: null, definition_name: null, placements: 1, instances: [],
    accepted: false, family: null, verdict: { kind: 'cappable' }, rims: [RIM], branching_vertices: 0, islands: 1,
    ...over,
  }
}
const COUNTS = { objects: 10, solids: 5, flat_sheets: 1, bent_sheets: 0, cappable: 2, holes: 1, mixed: 0, non_manifold: 1, seam_families: 0 }
const WIRE = {
  weld: 0.000002, weld_pairs: 400, weld_vertices: 312, weld_max_gap: 0.000001, folds: 0, branching_vertices: 2,
  islands: 1, hole_rims: 7, hole_rims_planar: 3, hole_rims_warped: 4, outer_rims: 0,
  fill_rims: [0, 1, 2, 3, 4, 5, 6], filled_rims: 7, fill_curved: 4, pieces: 0,
}

const ROWS = [
  row({ object: '1', name: 'Roof', rims: [RIM, RIM, RIM] }),
  row({ object: '3', name: 'Floor', verdict: { kind: 'flat_sheet', holes: 0 } }),
  row({ object: '5', name: 'Knot', verdict: { kind: 'non_manifold' }, branching_vertices: 2 }),
]
const FAMILY = [
  row({ object: '1', name: 'Group#18', family: 0 }),
  row({ object: '2', name: 'Group#18', family: 0, verdict: { kind: 'flat_sheet', holes: 0 } }),
]

function makeScene(rows = ROWS, families: unknown[] = []) {
  return {
    health_report_json: vi.fn(() => JSON.stringify({ rows, families, counts: COUNTS })),
    health_rim_highlight: vi.fn(() => new Float32Array([0, 0, 0, 1, 1, 1])),
    health_rim_segments: vi.fn(() => new Float32Array()),
    last_import_object_ids: vi.fn(() => new BigUint64Array()),
    group_members: () => [],
    instance_expanded_members: vi.fn(() => new BigUint64Array()),
    mend_census_json: vi.fn(() => JSON.stringify(WIRE)),
    mend_census_points: vi.fn(() => new Float32Array([1, 2, 3])),
    weld_range: vi.fn(() => new Float64Array([1e-9, 1e-4])),
    default_weld_distance: vi.fn(() => 0.0000019),
    history_generation: vi.fn(() => 1n),
    cap_rims: vi.fn(() => JSON.stringify({ faces: 1, closed: true, reversed: false })),
    set_accepted_surface: vi.fn(),
    api_connection_open: vi.fn(() => 3),
    api_connection_close: vi.fn(),
    object_public_ids: vi.fn((ids: BigUint64Array) => Array.from(ids, (id) => `obj_${id}`)),
    api_dispatch: vi.fn(taggedDispatch((_c: number, raw: string) => {
      const req = JSON.parse(raw) as { id: number }
      return JSON.stringify({ jsonrpc: '2.0', id: req.id, result: { results: [] } })
    })),
  }
}

function setup(scene = makeScene()) {
  const props = {
    scene: scene as unknown as WasmScene,
    docRev: 0,
    selectedIds: [],
    scope: 'document' as const,
    onScopeChange: vi.fn(),
    objectFilter: null,
    onClearObjectFilter: vi.fn(),
    onSelectNode: vi.fn(),
    onIsolate: vi.fn(),
    onClearIsolation: vi.fn(),
    onFrameBounds: vi.fn(),
    onOverlayChange: vi.fn(),
    onGeometryChanged: vi.fn(),
    onToast: vi.fn(),
    lookAlikeCount: 3,
    onLinkLookAlikes: vi.fn(),
  }
  render(<ModelHealthPanel {...props} />)
  return { scene, props }
}

const rowEl = (id: string) => document.querySelector(`[data-health-row="${id}"]`) as HTMLElement

function expectNoWrites(scene: ReturnType<typeof makeScene>): void {
  expect(scene.cap_rims).not.toHaveBeenCalled()
  expect(scene.set_accepted_surface).not.toHaveBeenCalled()
  expect(scene.api_dispatch).not.toHaveBeenCalled()
}

describe('document_busy: Model Health rows', () => {
  it('a row is aria-disabled; click, Enter and Space pulse and neither select, isolate nor frame', () => {
    const { props } = setup()
    const target = rowEl('1')
    hold()
    expectBlockedRow(target)
    expectPulse(() => fireEvent.click(target))
    expectPulse(() => fireEvent.keyDown(target, { key: 'Enter' }))
    expectPulse(() => fireEvent.keyDown(target, { key: ' ' }))
    expect(props.onSelectNode).not.toHaveBeenCalled()
    expect(props.onIsolate).not.toHaveBeenCalled()
    expect(props.onFrameBounds).not.toHaveBeenCalled()
  })

  it('rows select again once the command ends', () => {
    const { props } = setup()
    hold()
    release()
    expect(rowEl('1').closest('[aria-disabled="true"]')).toBeNull()
    fireEvent.click(rowEl('1'))
    expect(props.onSelectNode).toHaveBeenCalledOnce()
  })
})

describe('document_busy: Model Health repairs', () => {
  it.each([
    ['1', 'Close'],
    ['1', 'Close this opening'],
    ['1', 'Keep as is'],
    ['3', 'Add thickness…'],
    ['5', 'Mend'],
  ])('the selected row %s action "%s" is disabled with the reason', (id, name) => {
    const { scene } = setup()
    fireEvent.click(rowEl(id))
    const button = within(rowEl(id)).getByRole('button', { name })
    hold()
    expectOff(button)
    fireEvent.click(button)
    expect(screen.queryByRole('dialog')).toBeNull()
    expectNoWrites(scene)
  })

  it('rim stepping only moves the camera and stays available', () => {
    setup()
    fireEvent.click(rowEl('1'))
    const next = screen.getByRole('button', { name: 'Next opening' })
    hold()
    expect(next).not.toBeDisabled()
  })

  it('every group header action is disabled with the reason; collapsing is not', async () => {
    const { scene } = setup()
    const buttons = Array.from(document.querySelectorAll<HTMLButtonElement>('[data-health-batch]'))
    const keys = buttons.map((b) => b.dataset.healthBatch!.split(':')[0])
    expect(keys).toEqual(expect.arrayContaining(['close', 'thicken', 'mark', 'mend']))
    hold()
    for (const b of buttons) {
      expectOff(b)
      fireEvent.click(b)
    }
    await flushTimers()
    expectNoWrites(scene)
    expect(screen.getByRole('button', { name: /Flat panels/ })).not.toBeDisabled()
  })

  it('a split shape\'s Rejoin buttons are disabled with the reason', async () => {
    const scene = makeScene(FAMILY, [{ members: ['1', '2', '3'], shared_rims: 1 }])
    setup(scene)
    const rejoin = screen.getByRole('button', { name: 'Rejoin' })
    hold()
    expectOff(rejoin)
    fireEvent.click(rejoin)
    await flushTimers()
    expectNoWrites(scene)
  })

  it('Link identical copies is disabled with the reason', () => {
    const { props } = setup()
    const link = document.querySelector('[data-look-alike-notice] button') as HTMLButtonElement
    hold()
    expectOff(link)
    fireEvent.click(link)
    expect(props.onLinkLookAlikes).not.toHaveBeenCalled()
  })

  it('an open Add thickness dialog: confirm is disabled with the reason and writes nothing', async () => {
    const { scene } = setup()
    fireEvent.click(rowEl('3'))
    fireEvent.click(within(rowEl('3')).getByRole('button', { name: 'Add thickness…' }))
    const dialog = screen.getByRole('dialog')
    hold()
    const confirm = within(dialog).getByRole('button', { name: 'Add thickness' })
    expectOff(confirm)
    fireEvent.click(confirm)
    await flushTimers()
    expect(dialog.isConnected).toBe(true)
    expectNoWrites(scene)
    fireEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }))
    expect(screen.queryByRole('dialog')).toBeNull()
  })

  it('a batch clicked just before busy began never runs', async () => {
    const { scene } = setup()
    fireEvent.click(document.querySelector('[data-health-batch^="close:"]')!)
    hold()
    await flushTimers()
    expectNoWrites(scene)
  })
})

describe('a pending open or import holds the document (the plugin store is not set)', () => {
  it('Mend clicked just before the open began never runs and pulses', async () => {
    const { scene } = setup()
    fireEvent.click(rowEl('5'))
    fireEvent.click(within(rowEl('5')).getByRole('button', { name: 'Mend' }))
    act(() => setOpenHold(true))
    const before = getBusyPulse()
    await flushTimers()
    expectNoWrites(scene)
    expect(getBusyPulse(), 'the dropped click is answered with a pulse').toBeGreaterThan(before)
  })

  it('a group batch started under the hold pulses and writes nothing', async () => {
    const { scene } = setup()
    act(() => setOpenHold(true))
    expectPulse(() => fireEvent.click(document.querySelector('[data-health-batch^="close:"]')!))
    await flushTimers()
    expectNoWrites(scene)
  })

  it('a batch clicked just before the open began never runs', async () => {
    const { scene } = setup()
    fireEvent.click(document.querySelector('[data-health-batch^="close:"]')!)
    act(() => setOpenHold(true))
    const before = getBusyPulse()
    await flushTimers()
    expectNoWrites(scene)
    expect(getBusyPulse(), 'the dropped click is answered with a pulse').toBeGreaterThan(before)
  })

  it('Mend under the hold pulses and writes nothing', async () => {
    const { scene } = setup()
    fireEvent.click(rowEl('5'))
    act(() => setOpenHold(true))
    expectPulse(() => fireEvent.click(within(rowEl('5')).getByRole('button', { name: 'Mend' })))
    await flushTimers()
    expectNoWrites(scene)
  })
})
