/**
 * The command palette while a plugin command holds the document
 * (docs/design/lost-actions.md D10, D13): the palette opens and searches; a
 * blocked row is listed greyed with the reason and does not run.
 */
import { act, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { setBusy } from '../api/busyState'
import { busyBlocks } from '../busy/commandClass'
import { CommandPalette } from './CommandPalette'
import { clearRecent, getRecent } from './recency'
import { paletteEntries, type PaletteEntry, type PaletteGate } from './registry'
import { rankEntries } from './search'

const REASON = 'Waiting for Cut List to finish'
const hold = () => act(() => setBusy({ plugin: 'com.example.parts', pluginName: 'Parts', label: 'Cut List', startedAt: 0, cancel: () => {} }))
const release = () => act(() => setBusy(null))

beforeEach(() => clearRecent())
afterEach(() => release())

/** Entries App adds at run time, one of each family it can. */
const EXTRA = [
  { id: 'jump-node:object:1', label: 'Zzqx node', description: 'n', group: 'Model' },
  { id: 'jump-tag:walls', label: 'Zzqx tag', description: 't', group: 'Model' },
  { id: 'insert-library:chair.hew', label: 'Zzqx chair', description: 'c', group: 'Library' },
  { id: 'plugin:com.example.parts:mark', label: 'Zzqx plugin', description: 'p', group: 'Extra' },
] as PaletteEntry[]

const entries = [...paletteEntries(), ...EXTRA]
const gatesAs = (open: boolean) =>
  Object.fromEntries(entries.flatMap((e) => (e.gate === undefined ? [] : [[e.gate, open]]))) as Partial<Record<PaletteGate, boolean>>

const onRun = vi.fn()
const onClose = vi.fn()
const draw = (open = true) =>
  render(<CommandPalette open onClose={onClose} onRun={onRun} extraEntries={EXTRA} gates={gatesAs(open)} />)

/** The rows in the order shown (groups, ranked within). */
const order = () => {
  const ranked = rankEntries('', entries, getRecent())
  return (['Tools', 'Actions', 'Model', 'Library', 'Extra'] as const).flatMap((g) => ranked.filter((e) => e.group === g))
}
/** Each row on screen with its entry. */
function rows(): { entry: PaletteEntry; row: HTMLElement }[] {
  const options = screen.getAllByRole('option')
  const shown = order()
  expect(options).toHaveLength(shown.length)
  return shown.map((entry, i) => {
    expect(options[i]).toHaveTextContent(entry.label)
    return { entry, row: options[i] }
  })
}
const greyed = (row: HTMLElement) => row.getAttribute('aria-disabled') === 'true'

describe('CommandPalette while the document is held (D13)', () => {
  it('lists every entry, each blocked one greyed with the reason', () => {
    draw()
    const free = rows().map((r) => r.entry.id)
    expect(rows().filter((r) => greyed(r.row))).toEqual([])
    hold()
    expect(rows().map((r) => r.entry.id)).toEqual(free)
    for (const { entry, row } of rows()) {
      if (busyBlocks(entry.id, true)) {
        expect(row, entry.id).toHaveAttribute('aria-disabled', 'true')
        expect(row, entry.id).toHaveTextContent(REASON)
      } else {
        expect(row, entry.id).not.toHaveAttribute('aria-disabled')
        expect(row, entry.id).not.toHaveTextContent(REASON)
      }
    }
    expect(rows().filter((r) => greyed(r.row)).length).toBeGreaterThan(60)
    expect(rows().filter((r) => !greyed(r.row)).length).toBeGreaterThan(20)
  })

  // Synchronous CPU: each hover renders all of the rows again, about 140 of
  // them. 3.5 s on an idle machine, 29 s on a fifth of a core.
  it('Enter and a click do nothing on a blocked row, and run a live one', { timeout: 60_000 }, () => {
    draw()
    hold()
    let x = 0
    for (const id of rows().map((r) => r.entry.id)) {
      const { row } = rows().find((r) => r.entry.id === id) as { row: HTMLElement }
      onRun.mockClear()
      onClose.mockClear()
      if (busyBlocks(id, true)) {
        x += 1
        fireEvent.mouseMove(row, { clientX: x, clientY: x })
        fireEvent.keyDown(window, { key: 'Enter' })
        fireEvent.click(row)
        expect(onRun, id).not.toHaveBeenCalled()
        expect(onClose, id).not.toHaveBeenCalled()
        expect(getRecent(), id).not.toContain(id)
      } else {
        x += 1
        fireEvent.mouseMove(row, { clientX: x, clientY: x })
        fireEvent.keyDown(window, { key: 'Enter' })
        expect(onRun.mock.calls, id).toEqual([[id]])
      }
    }
  })

  it('opens and searches while held', () => {
    hold()
    draw()
    fireEvent.change(screen.getByRole('textbox', { name: 'Search' }), { target: { value: 'union' } })
    const first = screen.getAllByRole('option')[0]
    expect(first).toHaveTextContent('Union')
    expect(first).toHaveTextContent(REASON)
    fireEvent.keyDown(window, { key: 'Enter' })
    expect(onRun).not.toHaveBeenCalled()
  })

  it('shows the busy reason, not its own, on a row also gated off (D10)', () => {
    draw(false)
    hold()
    for (const { entry, row } of rows()) {
      if (entry.gate === undefined || !busyBlocks(entry.id, true)) continue
      expect(row, entry.id).toHaveTextContent(REASON)
      expect(row, entry.id).not.toHaveTextContent('needs a selection')
      expect(row, entry.id).not.toHaveTextContent('nothing is locked')
    }
  })

  it('greys and restores its rows while open', () => {
    draw(false)
    const state = () => rows().map((r) => ({ id: r.entry.id, off: greyed(r.row), text: r.row.textContent }))
    const free = state()
    hold()
    expect(state()).not.toEqual(free)
    release()
    expect(state()).toEqual(free)
  })
})
