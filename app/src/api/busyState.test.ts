import { afterEach, describe, expect, it, vi } from 'vitest'
import { getBusy, getBusyPulse, pulseBusy, setBusy, subscribeBusy, type BusyState } from './busyState'

const state = (label: string | null): BusyState => ({
  plugin: 'com.example.parts',
  pluginName: 'Parts Lists',
  label,
  startedAt: 0,
  cancel: () => {},
})

describe('busyState', () => {
  afterEach(() => setBusy(null))

  it('starts free and holds what was set', () => {
    expect(getBusy()).toBeNull()
    const busy = state('Cut list')
    setBusy(busy)
    expect(getBusy()).toBe(busy)
    setBusy(null)
    expect(getBusy()).toBeNull()
  })

  it('tells subscribers about each change, once, until they unsubscribe', () => {
    const listener = vi.fn()
    const unsubscribe = subscribeBusy(listener)
    const busy = state(null)
    setBusy(busy)
    setBusy(busy) // no change, no call
    setBusy(null)
    expect(listener).toHaveBeenCalledTimes(2)
    unsubscribe()
    setBusy(state('x'))
    expect(listener).toHaveBeenCalledTimes(2)
  })
})

describe('pulseBusy (D9)', () => {
  afterEach(() => setBusy(null))

  it('adds one to the pulse counter each time, and leaves the busy state alone', () => {
    const busy = state('Cut list')
    setBusy(busy)
    const before = getBusyPulse()
    pulseBusy()
    expect(getBusyPulse()).toBe(before + 1)
    pulseBusy()
    expect(getBusyPulse()).toBe(before + 2)
    expect(getBusy()).toBe(busy)
  })
})
