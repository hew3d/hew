/**
 * `useBusyBlock` (D5, D7): the reason a command is blocked right now, for a
 * control to show.
 */
import { act, renderHook } from '@testing-library/react'
import { afterEach, describe, expect, it } from 'vitest'
import { setBusy, type BusyState } from '../api/busyState'
import { useBusyReason } from '../panels/busyReason'
import { useBusyBlock } from './commandClass'

const PLUGIN_ID = 'com.example.parts'

function busy(label: string | null, pluginName: string | null): BusyState {
  return { plugin: PLUGIN_ID, pluginName, label, startedAt: 0, cancel: () => {} }
}

const reasonFor = (id: string) => renderHook(() => useBusyBlock(id)).result

afterEach(() => {
  act(() => setBusy(null))
})

describe('useBusyBlock', () => {
  it('is undefined while the document is free', () => {
    expect(reasonFor('edit-delete').current).toBeUndefined()
  })

  it('follows the store: set, then cleared', () => {
    const reason = reasonFor('edit-delete')
    act(() => setBusy(busy('Cut List', 'Parts')))
    expect(reason.current).toBe('Waiting for Cut List to finish')
    act(() => setBusy(null))
    expect(reason.current).toBeUndefined()
  })

  it('is undefined for a live command while busy', () => {
    act(() => setBusy(busy('Cut List', 'Parts')))
    expect(reasonFor('view-top').current).toBeUndefined()
    expect(reasonFor('tool-orbit').current).toBeUndefined()
  })

  it('gives an unknown command the reason while busy', () => {
    act(() => setBusy(busy('Cut List', null)))
    expect(reasonFor('no-such-command').current).toBe('Waiting for Cut List to finish')
  })

  it('names the plugin when the command has no label', () => {
    act(() => setBusy(busy(null, 'Parts')))
    expect(reasonFor('edit-delete').current).toBe('Waiting for Parts to finish')
  })

  it('says "a plugin" with neither, and never shows the plugin id', () => {
    act(() => setBusy(busy(null, null)))
    const reason = reasonFor('edit-delete').current
    expect(reason).toBe('Waiting for a plugin to finish')
    expect(reason).not.toContain(PLUGIN_ID)
  })

  it('gives the same text as useBusyReason', () => {
    act(() => setBusy(busy('Cut List', 'Parts')))
    expect(renderHook(() => useBusyReason()).result.current).toBe(reasonFor('edit-delete').current)
  })
})
