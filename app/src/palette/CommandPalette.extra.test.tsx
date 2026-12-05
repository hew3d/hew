/**
 * The command palette's generic extra group: entries of the group `Extra`
 * (headed by the `extraGroupTitle` prop, last), with an optional `icon`
 * (a `data:` URL, drawn as an `<img>`) and `chip` (a name tag on the row).
 * They arrive through `extraEntries` and run through `onRun` like any
 * other.
 */

import { fireEvent, render, screen } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { CommandPalette } from './CommandPalette'
import { clearRecent, getRecent, recordRun } from './recency'
import type { PaletteEntry } from './registry'

const ICON = 'data:image/svg+xml;base64,PHN2Zy8+'
const extra = (id: string, over: Record<string, unknown> = {}): PaletteEntry =>
  ({ id, label: `Zzqx ${id}`, description: '', group: 'Extra', chip: 'Chip Name', ...over }) as PaletteEntry
const model: PaletteEntry = { id: 'jump-node:object:1', label: 'Zzqx model', description: 'm', group: 'Model' }

const draw = (entries: PaletteEntry[], props: Partial<React.ComponentProps<typeof CommandPalette>> = {}) =>
  render(<CommandPalette open onClose={vi.fn()} onRun={vi.fn()} extraEntries={entries} extraGroupTitle="Given Title" {...props} />)
const options = () => screen.getAllByRole('option')
const search = (q: string) => fireEvent.change(screen.getByRole('textbox', { name: 'Search' }), { target: { value: q } })

describe('CommandPalette extra group', () => {
  beforeEach(() => clearRecent())

  it('heads the group with the given title, after the others', () => {
    draw([extra('x:1'), model], { initialQuery: 'zzqx' })
    const title = screen.getByText('Given Title')
    const modelRow = screen.getByText('Zzqx model')
    expect(modelRow.compareDocumentPosition(title) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
    expect(title.compareDocumentPosition(screen.getByText('Zzqx x:1')) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
  })

  it('has no heading without entries', () => {
    draw([model], { initialQuery: 'zzqx' })
    expect(screen.queryByText('Given Title')).toBeNull()
  })

  it('draws a chip and the icon as an img, or the generic icon', () => {
    draw([extra('x:1', { icon: ICON }), extra('x:2')])
    search('zzqx')
    const [one, two] = options()
    expect(one).toHaveTextContent('Chip Name')
    expect(one.querySelector('img')).toHaveAttribute('src', ICON)
    expect(two.querySelector('img')).toBeNull()
    expect(two.querySelector('svg')).not.toBeNull()
  })

  it('finds an entry by its synonyms and runs it by id, remembering it', () => {
    const onRun = vi.fn()
    draw([extra('x:1', { synonyms: ['wombat'] })], { onRun })
    search('wombat')
    fireEvent.click(screen.getByText('Zzqx x:1'))
    expect(onRun).toHaveBeenCalledWith('x:1')
    expect(getRecent()[0]).toBe('x:1')
  })

  it('walks into the group with the arrow keys and runs with Enter', () => {
    const onRun = vi.fn()
    draw([model, extra('x:1')], { onRun })
    search('zzqx')
    fireEvent.keyDown(window, { key: 'ArrowDown' })
    fireEvent.keyDown(window, { key: 'Enter' })
    expect(onRun).toHaveBeenCalledWith('x:1')
  })

  // A recent entry whose owner is gone (removed, turned off, or not usable
  // right now) is passed over: no row, no gap in the "Recent:" line.
  it('skips recent ids that name no present entry', () => {
    recordRun('tool-rotate')
    recordRun('tool-move')
    recordRun('x:here')
    recordRun('x:gone')
    recordRun('x:gone-too')
    const onRun = vi.fn()
    draw([extra('x:here')], { onRun })
    expect(screen.getByText(/^Recent:/).textContent).toBe('Recent: Zzqx x:here, Move, Rotate')
    expect(options().every((o) => !o.textContent!.includes('gone'))).toBe(true)
    fireEvent.keyDown(window, { key: 'Enter' })
    expect(onRun).toHaveBeenCalledTimes(1)
    expect(onRun.mock.calls[0][0]).not.toMatch(/gone/)
  })

  it('shows hostile text as text', () => {
    const text = '<img src=x onerror=alert(1)>'
    const { container } = draw([extra('x:1', { label: text, chip: `${text}c` })], { initialQuery: 'onerror', extraGroupTitle: text })
    expect(container.querySelector('img[src="x"]')).toBeNull()
    expect(options()[0]).toHaveTextContent(text)
  })
})
