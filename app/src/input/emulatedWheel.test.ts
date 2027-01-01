// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from 'vitest'
import { WHEEL_QUIET_MS, createWheelGuard, installEmulatedWheelGuard } from './emulatedWheel'
import { AT_REST, reportMotion, type SixAxisMotion } from './navigationDevice'

const PUSHED: SixAxisMotion = { t: [0, 120, 0], r: [0, 0, 0] }

describe('the wheel guard', () => {
  it('keeps the wheel before the cap has ever moved', () => {
    expect(createWheelGuard().drops(1000)).toBe(false)
  })

  it('drops the wheel while the cap is deflected, however long it is held', () => {
    const guard = createWheelGuard()
    guard.motion(PUSHED, 1000)
    expect(guard.drops(1001)).toBe(true)
    expect(guard.drops(1000 + 60_000)).toBe(true)
  })

  it('drops it for a moment after the cap comes to rest, then gives it back', () => {
    const guard = createWheelGuard()
    guard.motion(PUSHED, 1000)
    guard.motion(AT_REST, 2000)
    expect(guard.drops(2000 + WHEEL_QUIET_MS - 1)).toBe(true)
    expect(guard.drops(2000 + WHEEL_QUIET_MS + 1)).toBe(false)
  })

  it('never drops on a clock that went back', () => {
    const guard = createWheelGuard()
    guard.motion(AT_REST, 2000)
    expect(guard.drops(1500)).toBe(false)
  })
})

describe('installed on a window', () => {
  afterEach(() => vi.useRealTimers())

  it('stops the wheel events of a moving cap before any other listener, and only those', () => {
    vi.useFakeTimers({ toFake: ['performance'] })
    installEmulatedWheelGuard(window)
    const seen = vi.fn()
    window.addEventListener('wheel', seen, true)
    const turn = () => {
      const ev = new WheelEvent('wheel', { deltaY: 100, bubbles: true, cancelable: true })
      document.body.dispatchEvent(ev)
      return ev
    }
    expect(turn().defaultPrevented).toBe(false)
    expect(seen).toHaveBeenCalledTimes(1)

    reportMotion(PUSHED)
    expect(turn().defaultPrevented).toBe(true)
    reportMotion(AT_REST)
    vi.advanceTimersByTime(WHEEL_QUIET_MS - 10)
    turn()
    expect(seen).toHaveBeenCalledTimes(1)

    vi.advanceTimersByTime(20)
    expect(turn().defaultPrevented).toBe(false)
    expect(seen).toHaveBeenCalledTimes(2)
    window.removeEventListener('wheel', seen, true)
  })
})
