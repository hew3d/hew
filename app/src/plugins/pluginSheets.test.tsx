/**
 * The two sheets Hew draws for a plugin: the form of `hew.ui.ask`
 * (`AskSheet`) and the confirmation of `hew.ui.open_url` (`OpenUrlSheet`).
 * Both are modal, carry the plugin's name, start on Cancel and accept only
 * by a press of their own button.
 */
import { fireEvent, render, screen } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { requiresPreview } from '../test/requiresPreview'
import { AskSheet, type AskField, type AskSheetProps } from './AskSheet'
import { OpenUrlSheet } from './OpenUrlSheet'

beforeEach((ctx) => requiresPreview(ctx, 'plugins'))

/** The sheet's outermost element: it marks itself as a plugin sheet (so a
 *  page under it leaves Escape alone) and stands above the busy notice. */
function expectModal(): HTMLElement {
  const box = screen.getByRole('dialog')
  expect(box).toHaveAttribute('aria-modal', 'true')
  const sheet = document.querySelector<HTMLElement>('[data-plugin-sheet]') as HTMLElement
  expect(sheet).not.toBeNull()
  expect(sheet.contains(box) || sheet === box).toBe(true)
  expect(Number(sheet.style.zIndex)).toBeGreaterThan(101)
  return box
}

/** Stands in for the app's units: metres, written as millimetres. */
const lengths = {
  format: (meters: number): string => `${Math.round(meters * 1000)} mm`,
  parse: (text: string): number | null => {
    const m = /^\s*(-?\d+(?:\.\d+)?)\s*(mm)?\s*$/.exec(text)
    return m === null ? null : Number(m[1]) / 1000
  },
}

function ask(over: Partial<AskSheetProps> = {}) {
  const onSubmit = vi.fn()
  const onCancel = vi.fn()
  const view = render(<AskSheet pluginName="Cut List" title="Pack the parts" fields={[]} lengths={lengths} onSubmit={onSubmit} onCancel={onCancel} {...over} />)
  return { ...view, onSubmit, onCancel }
}
const ok = (): HTMLButtonElement => screen.getByRole('button', { name: 'OK' })
const cancel = (): HTMLButtonElement => screen.getByRole('button', { name: 'Cancel' })
const type = (label: string, value: string): void => void fireEvent.change(screen.getByLabelText(label), { target: { value } })

const all: AskField[] = [
  { id: 'grain', kind: 'check', label: 'Follow the grain', default: true },
  { id: 'rotate', kind: 'check', label: 'Allow rotating' },
  { id: 'sheet', kind: 'text', label: 'Sheet name', default: 'Ply', placeholder: 'A name' },
  { id: 'note', kind: 'text', label: 'Note' },
  { id: 'copies', kind: 'number', label: 'Copies', default: 2, min: 1, max: 9 },
  { id: 'kerf', kind: 'length', label: 'Kerf', default: 0.0031764 },
  { id: 'stock', kind: 'select', label: 'Stock', options: ['Birch', 'Oak'], default: 'Oak' },
  { id: 'edge', kind: 'select', label: 'Edge', options: ['None', 'Band'] },
]

describe('AskSheet', () => {
  it("is a modal under the plugin's name, with the title, every field and OK and Cancel", () => {
    ask({ fields: all })
    const box = expectModal()
    expect(box).toHaveTextContent('Cut List')
    expect(box).toHaveTextContent('Pack the parts')
    for (const field of all) expect(screen.getByLabelText(field.label)).toBeInTheDocument()
    expect(screen.getByLabelText('Sheet name')).toHaveAttribute('placeholder', 'A name')
    expect(ok()).toBeInTheDocument()
    expect(cancel()).toBeInTheDocument()
  })

  it('answers one value per field by id; a length it was not asked to change keeps every digit', () => {
    const { onSubmit, onCancel } = ask({ fields: all })
    expect(screen.getByLabelText('Kerf')).toHaveValue('3 mm')
    fireEvent.click(ok())
    expect(onSubmit.mock.calls).toEqual([
      [{ grain: true, rotate: false, sheet: 'Ply', note: '', copies: 2, kerf: 0.0031764, stock: 'Oak', edge: 'None' }],
    ])
    expect(onCancel).not.toHaveBeenCalled()
  })

  it('answers what was entered; a length comes back in metres', () => {
    const { onSubmit } = ask({ fields: all })
    fireEvent.click(screen.getByLabelText('Follow the grain'))
    type('Note', 'two sides')
    type('Copies', '4')
    type('Kerf', '2.5 mm')
    type('Edge', 'Band')
    fireEvent.click(ok())
    expect(onSubmit.mock.calls[0][0]).toMatchObject({ grain: false, note: 'two sides', copies: 4, kerf: 0.0025, edge: 'Band' })
  })

  it('OK waits while a number or a length is empty, unreadable or out of range', () => {
    const { onSubmit } = ask({
      fields: [
        { id: 'copies', kind: 'number', label: 'Copies', min: 1, max: 9 },
        { id: 'kerf', kind: 'length', label: 'Kerf', min: 0.001, max: 0.01 },
      ],
    })
    expect(ok()).toBeDisabled()
    type('Kerf', '2')
    expect(ok()).toBeDisabled()
    for (const bad of ['', '0', '10']) {
      type('Copies', bad)
      expect(ok()).toBeDisabled()
    }
    type('Copies', '9')
    expect(ok()).toBeEnabled()
    for (const bad of ['', 'a lot', '0.5 mm', '11 mm']) {
      type('Kerf', bad)
      expect(ok()).toBeDisabled()
    }
    fireEvent.click(ok())
    expect(onSubmit).not.toHaveBeenCalled()
    type('Kerf', '10 mm')
    expect(ok()).toBeEnabled()
  })

  it('starts on Cancel; Enter in a field accepts nothing', () => {
    const { onSubmit } = ask({ fields: all })
    expect(cancel()).toHaveFocus()
    for (const label of ['Sheet name', 'Copies', 'Kerf', 'Follow the grain', 'Stock']) {
      const el = screen.getByLabelText(label)
      // `fireEvent` answers false when the default was prevented; a form's
      // implicit submission would follow an unprevented Enter.
      fireEvent.keyDown(el, { key: 'Enter' })
      fireEvent.keyUp(el, { key: 'Enter' })
    }
    const form = screen.getByRole('dialog').querySelector('form')
    if (form !== null) fireEvent.submit(form)
    expect(onSubmit).not.toHaveBeenCalled()
  })

  it('Cancel and Escape cancel; an Escape that ends an input-method composition does not', () => {
    const { onSubmit, onCancel } = ask({ fields: all })
    fireEvent.keyDown(screen.getByLabelText('Note'), { key: 'Escape', isComposing: true })
    expect(onCancel).not.toHaveBeenCalled()
    fireEvent.keyDown(screen.getByLabelText('Note'), { key: 'Escape' })
    expect(onCancel).toHaveBeenCalledTimes(1)
    fireEvent.click(cancel())
    expect(onCancel).toHaveBeenCalledTimes(2)
    expect(onSubmit).not.toHaveBeenCalled()
  })

  it('two presses of OK answer once', () => {
    const { onSubmit } = ask()
    const button = ok()
    fireEvent.click(button)
    fireEvent.click(button)
    expect(onSubmit.mock.calls).toEqual([[{}]])
  })

  it("takes the plugin's button labels, accept first", () => {
    const { onSubmit, onCancel } = ask({ buttons: ['Pack', 'Not now'] })
    expect(screen.getByRole('button', { name: 'Not now' })).toHaveFocus()
    fireEvent.click(screen.getByRole('button', { name: 'Pack' }))
    expect(onSubmit).toHaveBeenCalledTimes(1)
    expect(onCancel).not.toHaveBeenCalled()
  })

  it('cleans every text the plugin wrote and shows it as text', () => {
    ask({
      pluginName: 'Evil‮<img src=x>' + 'a'.repeat(200),
      title: '<b>Hi</b>​',
      fields: [{ id: 'a', kind: 'select', label: 'La‮bel', options: ['<i>x</i>‮'] }],
      buttons: ['G​o', 'No‮'],
    })
    const box = screen.getByRole('dialog')
    expect(box.textContent).not.toMatch(/[‮​]/)
    expect(box.textContent).not.toContain('a'.repeat(65))
    expect(box).toHaveTextContent('<b>Hi</b>')
    expect(box.querySelector('img, b, i')).toBeNull()
    expect(screen.getByLabelText('Label')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Go' })).toBeInTheDocument()
  })

  it('a select answers the option as the plugin wrote it, even when it was cleaned for display', () => {
    const { onSubmit } = ask({ fields: [{ id: 'a', kind: 'select', label: 'Pick', options: ['x​y', 'xy'], default: 'x​y' }] })
    fireEvent.click(ok())
    expect(onSubmit.mock.calls).toEqual([[{ a: 'x​y' }]])
  })

  it("a text field shows its starting text cleaned, and one left as shown answers the plugin's own", () => {
    const fields: AskField[] = [
      { id: 'kept', kind: 'text', label: 'Kept', default: 'x\u200By\u202E' },
      { id: 'edited', kind: 'text', label: 'Edited', default: 'x\u200By' },
    ]
    const { onSubmit } = ask({ fields })
    expect(screen.getByLabelText('Kept')).toHaveValue('xy')
    type('Edited', 'xyz')
    fireEvent.click(ok())
    expect(onSubmit.mock.calls).toEqual([[{ kept: 'x\u200By\u202E', edited: 'xyz' }]])
  })
})

function openUrl(url: string, pluginName = 'Cut List') {
  const onOpen = vi.fn()
  const onCancel = vi.fn()
  const view = render(<OpenUrlSheet pluginName={pluginName} url={url} onOpen={onOpen} onCancel={onCancel} />)
  return { ...view, onOpen, onCancel }
}
const openButton = (): HTMLButtonElement => screen.getByRole('button', { name: 'Open' })

describe('OpenUrlSheet', () => {
  const URL_LONG = `https://example.com/${'a'.repeat(1000)}/${'b'.repeat(990)}?end=yes`.slice(0, 2048)

  it("is a modal under the plugin's name that shows the whole address, uncut", () => {
    expect(URL_LONG.length).toBeGreaterThan(1900)
    openUrl(URL_LONG)
    const box = expectModal()
    expect(box).toHaveTextContent('Cut List')
    expect(box.textContent).toContain(URL_LONG)
    expect(box.textContent).not.toContain('…')
  })

  it('shows the address alone in its own block, as text and not as a link', () => {
    openUrl('https://example.com/help?a=<b>1</b>')
    const code = screen.getByRole('dialog').querySelector('code') as HTMLElement
    expect(code.textContent).toBe('https://example.com/help?a=<b>1</b>')
    expect(screen.getByRole('dialog').querySelector('a, b')).toBeNull()
  })

  it("names the host on a line of its own above the whole address, in the parser's ASCII form (R39)", () => {
    openUrl('https://xn--bcher-kva.example/a?b=1')
    const dialog = screen.getByRole('dialog')
    const host = dialog.querySelector('[data-url-host]') as HTMLElement
    const code = dialog.querySelector('code') as HTMLElement
    expect(host.textContent).toBe('xn--bcher-kva.example')
    expect(host.getAttribute('dir')).toBe('ltr')
    expect(host.contains(code)).toBe(false)
    // Above: the host comes first in the document's order.
    expect(host.compareDocumentPosition(code) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
    expect(code.textContent).toBe('https://xn--bcher-kva.example/a?b=1')
  })

  it('shows a loopback host as it is', () => {
    openUrl('http://127.0.0.1:8080/tool')
    expect((screen.getByRole('dialog').querySelector('[data-url-host]') as HTMLElement).textContent).toBe('127.0.0.1')
  })

  it('never draws a character that would reorder or hide part of the address', () => {
    openUrl('https://example.com/‮gnp.exe​', 'N‮ame')
    expect(screen.getByRole('dialog').textContent).not.toMatch(/[‮​]/)
  })

  it('Cancel is the default: it has focus, and Enter opens nothing', () => {
    const { onOpen, onCancel } = openUrl('https://example.com/')
    expect(cancel()).toHaveFocus()
    fireEvent.keyDown(screen.getByRole('dialog'), { key: 'Enter' })
    fireEvent.keyDown(window, { key: 'Enter' })
    expect(onOpen).not.toHaveBeenCalled()
    fireEvent.click(cancel())
    expect(onCancel).toHaveBeenCalledTimes(1)
    expect(onOpen).not.toHaveBeenCalled()
  })

  it('Escape cancels', () => {
    const { onOpen, onCancel } = openUrl('https://example.com/')
    fireEvent.keyDown(cancel(), { key: 'Escape' })
    expect(onCancel).toHaveBeenCalledTimes(1)
    expect(onOpen).not.toHaveBeenCalled()
  })

  it('Open calls back inside the click, once (a browser only opens a tab from the click itself)', () => {
    const { onOpen, onCancel } = openUrl('https://example.com/')
    const button = openButton()
    let during = -1
    button.parentElement?.addEventListener('click', () => (during = onOpen.mock.calls.length))
    fireEvent.click(button)
    expect(onOpen).toHaveBeenCalledTimes(1)
    fireEvent.click(button)
    expect(onOpen).toHaveBeenCalledTimes(1)
    expect(onCancel).not.toHaveBeenCalled()
    expect(during).not.toBe(-1)
  })
})
