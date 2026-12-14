/** The reason a blocked control gives (docs lost-actions D7). */
import { act, renderHook } from '@testing-library/react'
import { afterEach, describe, expect, it } from 'vitest'
import { setBusy, type BusyState } from '../api/busyState'
import { useBusyReason } from './busyReason'

const ID = 'com.example.parts'
const state = (label: string | null, pluginName: string | null): BusyState => ({
  plugin: ID,
  pluginName,
  label,
  startedAt: 0,
  cancel: () => {},
})

describe('useBusyReason', () => {
  afterEach(() => act(() => setBusy(null)))

  it('is undefined while the document is free', () => {
    expect(renderHook(() => useBusyReason()).result.current).toBeUndefined()
  })

  it.each([
    ['the command label', 'Cut list', 'Parts Lists', 'Waiting for Cut list to finish'],
    ['the label when there is no plugin name', 'Cut list', null, 'Waiting for Cut list to finish'],
    ['the plugin name', null, 'Parts Lists', 'Waiting for Parts Lists to finish'],
    ['no raw id when there is neither', null, null, 'Waiting for a plugin to finish'],
  ])('names %s', (_what, label, pluginName, text) => {
    const hook = renderHook(() => useBusyReason())
    act(() => setBusy(state(label, pluginName)))
    expect(hook.result.current).toBe(text)
    act(() => setBusy(null))
    expect(hook.result.current).toBeUndefined()
  })
})
