// @vitest-environment jsdom
/**
 * Lost actions D6: a key another frame reports decides "a plugin command holds
 * the document" the way the funnel does, from the busy store OR the scene
 * (`busyNow`), not from the store alone. With the store empty and the scene
 * held, the key is blocked and pulses; it never reaches `run`.
 */
import { renderHook } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { getBusy, getBusyPulse, setBusy } from '../api/busyState'
import { dispatchForwardedKey, type ForwardedKey } from './forwarded'
import { resetAllChords } from './keymap'
import { useKeymapDispatch, type KeymapDispatchOptions } from './useKeymap'

function key(k: string, over: Partial<ForwardedKey> = {}): ForwardedKey {
  return {
    key: k,
    code: `Key${k.toUpperCase()}`,
    keyCode: 0,
    alt: false,
    ctrl: false,
    meta: false,
    shift: false,
    repeat: false,
    isComposing: false,
    ...over,
  }
}

const unmounts: (() => void)[] = []
function mount(over: Partial<KeymapDispatchOptions> = {}) {
  const run = vi.fn<(id: string) => void>()
  const rendered = renderHook(() => useKeymapDispatch({ isMac: false, nativeMenu: false, run, ...over }))
  unmounts.push(rendered.unmount)
  return run
}

afterEach(() => {
  for (const unmount of unmounts.splice(0)) unmount()
  resetAllChords()
  setBusy(null)
})

describe('a forwarded key while only the scene is held (D6)', () => {
  it('is blocked, and pulses, when the busy store is empty', () => {
    const run = mount({ busyNow: () => true })
    expect(getBusy()).toBeNull()
    const pulses = getBusyPulse()
    // The Line tool's key: a model tool, which the funnel blocks while held.
    expect(dispatchForwardedKey(key('l'), { allowHistory: true })).toBeNull()
    expect(run).not.toHaveBeenCalled()
    expect(getBusyPulse()).toBeGreaterThan(pulses)
  })

  it('blocks Undo (a history key) the same way', () => {
    const run = mount({ busyNow: () => true })
    const pulses = getBusyPulse()
    expect(dispatchForwardedKey(key('z', { ctrl: true }), { allowHistory: true })).toBeNull()
    expect(run).not.toHaveBeenCalled()
    expect(getBusyPulse()).toBeGreaterThan(pulses)
  })

  it('still runs a navigation key (Orbit) while the scene is held', () => {
    const run = mount({ busyNow: () => true })
    const pulses = getBusyPulse()
    expect(dispatchForwardedKey(key('o'), { allowHistory: false })).toBe('tool-orbit')
    expect(run).toHaveBeenCalledWith('tool-orbit')
    expect(getBusyPulse()).toBe(pulses)
  })

  it('runs the key when neither the store nor the scene is held', () => {
    const run = mount({ busyNow: () => false })
    expect(dispatchForwardedKey(key('l'), { allowHistory: false })).toBe('tool-line')
    expect(run).toHaveBeenCalledWith('tool-line')
  })
})
