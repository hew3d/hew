import { act, fireEvent, screen } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { createPluginSheets, type SheetLayer } from './sheetLayer'

let layer: SheetLayer
afterEach(async () => {
  await act(async () => {
    layer.dispose()
    await Promise.resolve()
  })
})

const ask = (fields: Parameters<SheetLayer['sheets']['ask']>[0]['fields'], signal = new AbortController().signal) =>
  layer.sheets.ask({ plugin: 'com.example.ask', pluginName: 'Wombat List', title: 'Options', fields, buttons: null }, signal)

describe('the sheet layer', () => {
  it('answers with the plugin’s own text defaults and options, shown cleaned', async () => {
    layer = createPluginSheets()
    const hidden = 'a‮b​'
    let answer!: Promise<unknown>
    act(() => {
      answer = ask([
        { id: 'name', kind: 'text', label: 'Name', default: hidden },
        { id: 'pick', kind: 'select', label: 'Pick', options: [hidden, 'two'] },
      ])
    })
    expect(screen.getByRole('textbox', { name: 'Name' })).toHaveValue('ab')
    expect(screen.getByRole('option', { name: 'ab' })).toBeInTheDocument()
    await act(async () => void fireEvent.click(screen.getByRole('button', { name: 'OK' })))
    await expect(answer).resolves.toEqual({ values: { name: hidden, pick: hidden } })
    expect(screen.queryByRole('dialog')).toBeNull()
  })

  it('answers a text field the person changed with what they typed', async () => {
    layer = createPluginSheets()
    let answer!: Promise<unknown>
    act(() => {
      answer = ask([{ id: 'name', kind: 'text', label: 'Name', default: 'a​b' }])
    })
    fireEvent.change(screen.getByRole('textbox', { name: 'Name' }), { target: { value: 'typed' } })
    await act(async () => void fireEvent.click(screen.getByRole('button', { name: 'OK' })))
    await expect(answer).resolves.toEqual({ values: { name: 'typed' } })
  })

  it('closes a sheet whose signal aborts, answering cancel, and leaves the others', async () => {
    layer = createPluginSheets()
    const abort = new AbortController()
    let first!: Promise<unknown>
    let second!: Promise<boolean>
    act(() => {
      first = ask([], abort.signal)
      second = layer.sheets.openUrl({ plugin: 'com.example.url', pluginName: 'Other', url: 'https://example.com/' }, new AbortController().signal)
    })
    expect(screen.getAllByRole('dialog')).toHaveLength(2)
    await act(async () => abort.abort())
    await expect(first).resolves.toEqual({ cancelled: true })
    expect(screen.getAllByRole('dialog')).toHaveLength(1)
    await act(async () => void fireEvent.click(screen.getByRole('button', { name: 'Cancel' })))
    await expect(second).resolves.toBe(false)
  })

  it('opens the same address inside the click on Open, then answers true', async () => {
    const calls: string[] = []
    const open = vi.fn((url: string) => void calls.push(url))
    layer = createPluginSheets(open)
    let answer!: Promise<boolean>
    act(() => {
      answer = layer.sheets.openUrl({ plugin: 'com.example.url', pluginName: 'Wombat List', url: 'https://example.com/a?b=1' }, new AbortController().signal)
    })
    expect(open).not.toHaveBeenCalled()
    act(() => {
      screen.getByRole('button', { name: 'Open' }).click()
      // Before anything asynchronous could run.
      expect(calls).toEqual(['https://example.com/a?b=1'])
    })
    await expect(answer).resolves.toBe(true)
  })

  it('answers cancel for what is open when it goes', async () => {
    layer = createPluginSheets()
    let answer!: Promise<unknown>
    act(() => {
      answer = ask([])
    })
    await act(async () => layer.dispose())
    await expect(answer).resolves.toEqual({ cancelled: true })
  })
})
