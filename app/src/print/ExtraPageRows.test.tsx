/* oxlint-disable lingui/no-unlocalized-strings -- test data */
/**
 * Executable spec for `print/ExtraPageRows.tsx` (work package W4-tests;
 * M5-PLAN D16, D24, D29): a shared component that draws extra page rows,
 * their option fields and the "Drawing pages" box from `PrintRow[]`, and
 * carries no plugin words.
 *
 * Contract pinned here (props and markup are the implementer's to follow):
 * - props: `rows`, `drawingPagesBox` ('hidden' | 'on' | 'off'), optional
 *   `disabled`, and callbacks `onChecked(key, on)`,
 *   `onOption(key, fieldId, value)`, `onDrawingPages(on)`.
 * - nothing is rendered when there are no rows and the box is hidden;
 *   otherwise everything sits in one `data-testid="extra-page-rows"`.
 * - each row: a checkbox named by `row.text`, a `data-testid="extra-row-<key>"`
 *   container carrying `title` when `row.title` is set, the `status` text,
 *   and an element `data-testid="extra-spinner"` only while `spinner`.
 * - fields are labeled controls: check = checkbox, text = textbox, number and
 *   length = spinbutton, select = combobox with the choices' labels.
 * - number, length and text fields commit on blur (raw: the typed number, or
 *   '' when emptied); check and select commit on change.
 * - "Drawing pages" is a checkbox, checked when 'on'.
 */
import { readFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { fireEvent, render, screen, within } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { ExtraPageRows } from './ExtraPageRows'
import type { PrintField, PrintRow } from './extraRows'

const HERE = dirname(fileURLToPath(import.meta.url))

const FIELDS: PrintField[] = [
  { id: 'cols', kind: 'number', label: 'Columns', value: 3, min: 1, max: 9, step: 1 },
  { id: 'gap', kind: 'length', label: 'Gap', value: 0.01, min: 0, max: 0.1, step: 0.001 },
  { id: 'frame', kind: 'check', label: 'Frame', value: true },
  { id: 'note', kind: 'text', label: 'Note', value: 'hi' },
  { id: 'font', kind: 'select', label: 'Font', value: 'serif', choices: [{ value: 'serif', label: 'Serif' }, { value: 'mono', label: 'Mono' }] },
]

function row(over: Partial<PrintRow> = {}): PrintRow {
  return { key: 'a.b/x', text: 'Labels (Part Labels)', checked: false, disabled: false, title: null, status: '', spinner: false, note: null, fields: [], ...over }
}

function draw(rows: PrintRow[], box: 'hidden' | 'on' | 'off' = 'hidden', extra: { disabled?: boolean; touch?: boolean } = {}) {
  const cb = { onChecked: vi.fn(), onOption: vi.fn(), onDrawingPages: vi.fn() }
  const utils = render(<ExtraPageRows rows={rows} drawingPagesBox={box} {...extra} {...cb} />)
  return { ...utils, ...cb }
}

describe('ExtraPageRows', () => {
  it('draws nothing with no rows and no box', () => {
    const { container } = draw([], 'hidden')
    expect(container).toBeEmptyDOMElement()
  })

  it('puts everything in one container', () => {
    draw([row()], 'on')
    const c = screen.getByTestId('extra-page-rows')
    expect(within(c).getByRole('checkbox', { name: 'Labels (Part Labels)' })).toBeInTheDocument()
    expect(within(c).getByRole('checkbox', { name: 'Drawing pages' })).toBeInTheDocument()
  })

  it('a row is a checkbox named by its text; clicking it reports the key and the new state', () => {
    const { onChecked } = draw([row()])
    const box = screen.getByRole('checkbox', { name: 'Labels (Part Labels)' })
    expect(box).not.toBeChecked()
    fireEvent.click(box)
    expect(onChecked).toHaveBeenCalledWith('a.b/x', true)
  })

  it('a checked row is checked, and clicking it reports false', () => {
    const { onChecked } = draw([row({ checked: true })])
    const box = screen.getByRole('checkbox', { name: 'Labels (Part Labels)' })
    expect(box).toBeChecked()
    fireEvent.click(box)
    expect(onChecked).toHaveBeenCalledWith('a.b/x', false)
  })

  it('shows the status, and a spinner only while pending', () => {
    const { rerender } = render(<ExtraPageRows rows={[row({ checked: true, status: 'Getting pages…', spinner: true })]} drawingPagesBox="hidden" onChecked={vi.fn()} onOption={vi.fn()} onDrawingPages={vi.fn()} />)
    const r = screen.getByTestId('extra-row-a.b/x')
    expect(within(r).getByText('Getting pages…')).toBeInTheDocument()
    expect(within(r).getByTestId('extra-spinner')).toBeInTheDocument()
    rerender(<ExtraPageRows rows={[row({ checked: true, status: '3 pages' })]} drawingPagesBox="hidden" onChecked={vi.fn()} onOption={vi.fn()} onDrawingPages={vi.fn()} />)
    expect(within(screen.getByTestId('extra-row-a.b/x')).getByText('3 pages')).toBeInTheDocument()
    expect(screen.queryByTestId('extra-spinner')).not.toBeInTheDocument()
  })

  it('a disabled row is disabled and carries its title', () => {
    draw([row({ checked: true, disabled: true, title: 'This plugin stopped working' })])
    const box = screen.getByRole('checkbox', { name: 'Labels (Part Labels)' })
    expect(box).toBeDisabled()
    expect(box).toBeChecked()
    expect(screen.getByTestId('extra-row-a.b/x')).toHaveAttribute('title', 'This plugin stopped working')
  })

  it('a row with no title has no title attribute', () => {
    draw([row()])
    expect(screen.getByTestId('extra-row-a.b/x')).not.toHaveAttribute('title')
  })

  it('rows come out in the order given', () => {
    draw([row({ key: 'a/1', text: 'One (A)' }), row({ key: 'b/2', text: 'Two (B)' })])
    expect(screen.getAllByTestId(/^extra-row-/).map((e) => e.getAttribute('data-testid'))).toEqual(['extra-row-a/1', 'extra-row-b/2'])
  })

  describe('fields', () => {
    const rows = () => [row({ checked: true, fields: FIELDS })]

    it('draws one labeled control per field kind with the given values', () => {
      draw(rows())
      expect(screen.getByRole('spinbutton', { name: 'Columns' })).toHaveValue(3)
      expect(screen.getByRole('spinbutton', { name: 'Gap' })).toHaveValue(0.01)
      expect(screen.getByRole('checkbox', { name: 'Frame' })).toBeChecked()
      expect(screen.getByRole('textbox', { name: 'Note' })).toHaveValue('hi')
      const select = screen.getByRole('combobox', { name: 'Font' })
      expect(select).toHaveValue('serif')
      expect(within(select).getAllByRole('option').map((o) => o.textContent)).toEqual(['Serif', 'Mono'])
    })

    it('gives number and length fields their min, max and step', () => {
      draw(rows())
      const cols = screen.getByRole('spinbutton', { name: 'Columns' })
      expect(cols).toHaveAttribute('min', '1')
      expect(cols).toHaveAttribute('max', '9')
      expect(cols).toHaveAttribute('step', '1')
    })

    it('a number commits on blur with the typed number', () => {
      const { onOption } = draw(rows())
      const cols = screen.getByRole('spinbutton', { name: 'Columns' })
      fireEvent.change(cols, { target: { value: '7' } })
      expect(onOption).not.toHaveBeenCalled()
      fireEvent.blur(cols)
      expect(onOption).toHaveBeenCalledWith('a.b/x', 'cols', 7)
    })

    it('an emptied number commits an empty value on blur (the store turns it into the default)', () => {
      const { onOption } = draw(rows())
      const cols = screen.getByRole('spinbutton', { name: 'Columns' })
      fireEvent.change(cols, { target: { value: '' } })
      fireEvent.blur(cols)
      expect(onOption).toHaveBeenCalledWith('a.b/x', 'cols', '')
    })

    it('a text commits on blur', () => {
      const { onOption } = draw(rows())
      const note = screen.getByRole('textbox', { name: 'Note' })
      fireEvent.change(note, { target: { value: 'hello' } })
      fireEvent.blur(note)
      expect(onOption).toHaveBeenCalledWith('a.b/x', 'note', 'hello')
    })

    it('a check and a select commit on change', () => {
      const { onOption } = draw(rows())
      fireEvent.click(screen.getByRole('checkbox', { name: 'Frame' }))
      expect(onOption).toHaveBeenCalledWith('a.b/x', 'frame', false)
      fireEvent.change(screen.getByRole('combobox', { name: 'Font' }), { target: { value: 'mono' } })
      expect(onOption).toHaveBeenCalledWith('a.b/x', 'font', 'mono')
    })

    it('shows the value the store holds after a commit (a clamped number replaces what was typed)', () => {
      const { rerender } = draw(rows())
      const cols = screen.getByRole('spinbutton', { name: 'Columns' })
      fireEvent.change(cols, { target: { value: '999' } })
      fireEvent.blur(cols)
      const clamped = [row({ checked: true, fields: FIELDS.map((f) => (f.id === 'cols' ? { ...f, value: 9 } : f)) })]
      rerender(<ExtraPageRows rows={clamped} drawingPagesBox="hidden" onChecked={vi.fn()} onOption={vi.fn()} onDrawingPages={vi.fn()} />)
      expect(screen.getByRole('spinbutton', { name: 'Columns' })).toHaveValue(9)
    })

    it('a row with no fields draws none', () => {
      draw([row({ checked: true })])
      expect(screen.queryByRole('spinbutton')).not.toBeInTheDocument()
      expect(screen.queryByRole('textbox')).not.toBeInTheDocument()
    })

    it('fields are disabled with the whole component (a print or save in progress)', () => {
      draw(rows(), 'on', { disabled: true })
      for (const el of [screen.getByRole('spinbutton', { name: 'Columns' }), screen.getByRole('textbox', { name: 'Note' }), screen.getByRole('combobox', { name: 'Font' }), screen.getByRole('checkbox', { name: 'Frame' }), screen.getByRole('checkbox', { name: 'Labels (Part Labels)' }), screen.getByRole('checkbox', { name: 'Drawing pages' })]) {
        expect(el).toBeDisabled()
      }
    })
  })

  describe('the row note', () => {
    const NOTE = 'Prints in portrait, set by Labels (Part Labels)'

    it('is drawn under the row\'s status and above its fields, dimmed like the status', () => {
      draw([row({ checked: true, status: '2 pages', note: NOTE, fields: FIELDS })])
      const r = screen.getByTestId('extra-row-a.b/x')
      const note = within(r).getByText(NOTE)
      const status = within(r).getByText('2 pages')
      expect(note.style.opacity).toBe(status.style.opacity)
      expect(status.compareDocumentPosition(note) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
      const field = within(r).getByRole('spinbutton', { name: 'Columns' })
      expect(note.compareDocumentPosition(field) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
    })

    it('is drawn in the touch variant too', () => {
      draw([row({ checked: true, note: NOTE })], 'hidden', { touch: true })
      expect(screen.getByText(NOTE)).toBeInTheDocument()
    })

    it('is not part of the checkbox name, and a row without a note draws none', () => {
      draw([row({ note: NOTE }), row({ key: 'c.d/y', text: 'Tags (Tagger)' })])
      expect(screen.getByRole('checkbox', { name: 'Labels (Part Labels)' })).toBeInTheDocument()
      expect(within(screen.getByTestId('extra-row-c.d/y')).queryByText(/set by/)).not.toBeInTheDocument()
    })
  })

  describe('widths (P24 amendment)', () => {
    const rows = () => [row({ checked: true, fields: FIELDS })]
    const select = () => screen.getByRole('combobox', { name: 'Font' })

    it.each([[false], [true]])('a select wraps under its label and takes the row (touch %s)', (touch) => {
      draw(rows(), 'hidden', { touch })
      expect(select().closest('label')!.style.flexWrap).toBe('wrap')
      expect(select().style.flex).toBe('1 1 auto')
      expect(select().style.maxWidth).toBe('100%')
      expect(select().style.minWidth).toBe('0px')
    })

    it.each([[false], [true]])('a select\'s title is the selected choice\'s label (touch %s)', (touch) => {
      const choices = [{ value: 'a', label: 'First choice' }, { value: 'b', label: 'Second choice' }]
      draw([row({ checked: true, fields: [{ id: 's', kind: 'select', label: 'Sheet', value: 'b', choices }] })], 'hidden', { touch })
      expect(screen.getByRole('combobox', { name: 'Sheet' }).title).toBe('Second choice')
    })

    it.each([[false], [true]])('number and text inputs keep 160 (touch %s)', (touch) => {
      draw(rows(), 'hidden', { touch })
      expect(screen.getByRole('spinbutton', { name: 'Columns' }).style.maxWidth).toBe('160px')
      expect(screen.getByRole('textbox', { name: 'Note' }).style.maxWidth).toBe('160px')
    })
  })

  describe('the "Drawing pages" box', () => {
    it('is absent when hidden', () => {
      draw([row()], 'hidden')
      expect(screen.queryByRole('checkbox', { name: 'Drawing pages' })).not.toBeInTheDocument()
    })

    it('is checked when on, unchecked when off, and reports the new state', () => {
      const { onDrawingPages, rerender } = draw([row({ checked: true })], 'on')
      const box = screen.getByRole('checkbox', { name: 'Drawing pages' })
      expect(box).toBeChecked()
      fireEvent.click(box)
      expect(onDrawingPages).toHaveBeenCalledWith(false)
      rerender(<ExtraPageRows rows={[row({ checked: true })]} drawingPagesBox="off" onChecked={vi.fn()} onOption={vi.fn()} onDrawingPages={onDrawingPages} />)
      expect(screen.getByRole('checkbox', { name: 'Drawing pages' })).not.toBeChecked()
      fireEvent.click(screen.getByRole('checkbox', { name: 'Drawing pages' }))
      expect(onDrawingPages).toHaveBeenLastCalledWith(true)
    })
  })

  it('carries no plugin words, and imports nothing of plugins (the wall)', () => {
    const text = readFileSync(join(HERE, 'ExtraPageRows.tsx'), 'utf8')
    expect(text).not.toMatch(/plugin/i)
  })
})

describe('the dialogs stay free of plugin words', () => {
  it.each(['../panels/PrintDialog.tsx', '../shop/PrintSheet.tsx'])('%s', (file) => {
    expect(readFileSync(join(HERE, file), 'utf8')).not.toMatch(/plugin/i)
  })
})
