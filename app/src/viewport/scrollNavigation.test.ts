import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createScrollGesture, scrollAction, SCROLL_GESTURE_IDLE_MS } from './scrollNavigation'

const engine = vi.hoisted(() => ({ webKitGtk: false }))
vi.mock('../platform', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../platform')>()),
  get isWebKitGtk() {
    return engine.webKitGtk
  },
}))
afterEach(() => {
  engine.webKitGtk = false
})

const wheel = (over: Partial<Parameters<typeof scrollAction>[0]> = {}) => ({
  deltaX: 3,
  deltaY: 5,
  deltaMode: 0,
  shiftKey: false,
  ctrlKey: false,
  altKey: false,
  metaKey: false,
  ...over,
})

describe('scrollAction', () => {
  it('orbits with no modifier, as a drag by the reversed deltas', () => {
    expect(scrollAction(wheel())).toEqual({ mode: 'orbit', dx: -3, dy: -5 })
  })
  it('pans with Shift', () => {
    expect(scrollAction(wheel({ shiftKey: true }))).toEqual({ mode: 'pan', dx: -3, dy: -5 })
  })
  it.each(['ctrlKey', 'altKey', 'metaKey'] as const)('leaves %s alone, with or without Shift', (key) => {
    expect(scrollAction(wheel({ [key]: true }))).toBeNull()
    expect(scrollAction(wheel({ [key]: true, shiftKey: true }))).toBeNull()
  })
  it('scales line and page deltas', () => {
    expect(scrollAction(wheel({ deltaMode: 1 }))).toEqual({ mode: 'orbit', dx: -48, dy: -80 })
    expect(scrollAction(wheel({ deltaMode: 2 }))).toEqual({ mode: 'orbit', dx: -2400, dy: -4000 })
  })
})

// WebKitGTK exchanges the two deltas of a wheel event while Shift is down: a
// vertical wheel notch arrives as [93, 0].
describe('scrollAction with Shift in WebKitGTK', () => {
  it('pans vertically for a vertical scroll', () => {
    engine.webKitGtk = true
    expect(scrollAction(wheel({ deltaX: 93, deltaY: 0, shiftKey: true }))).toEqual({ mode: 'pan', dx: -0, dy: -93 })
  })
  it('pans horizontally for a horizontal scroll', () => {
    engine.webKitGtk = true
    expect(scrollAction(wheel({ deltaX: 0, deltaY: 93, shiftKey: true }))).toEqual({ mode: 'pan', dx: -93, dy: -0 })
  })
  it('exchanges both axes of a two-axis scroll', () => {
    engine.webKitGtk = true
    expect(scrollAction(wheel({ shiftKey: true }))).toEqual({ mode: 'pan', dx: -5, dy: -3 })
  })
  it('leaves an unshifted scroll alone', () => {
    engine.webKitGtk = true
    expect(scrollAction(wheel())).toEqual({ mode: 'orbit', dx: -3, dy: -5 })
  })
  it('keeps a horizontal Shift scroll horizontal in other engines', () => {
    expect(scrollAction(wheel({ deltaX: 93, deltaY: 0, shiftKey: true }))).toEqual({ mode: 'pan', dx: -93, dy: -0 })
  })
})

describe('createScrollGesture', () => {
  beforeEach(() => vi.useFakeTimers())
  afterEach(() => vi.useRealTimers())

  const hooks = () => {
    const log: string[] = []
    return {
      log,
      retarget: vi.fn((x: number, y: number) => void log.push(`retarget ${x},${y}`)),
      begin: vi.fn(() => void log.push('begin')),
      end: vi.fn(() => void log.push('end')),
    }
  }

  it('retargets and begins once for a run, and ends 150 ms after the last event', () => {
    const h = hooks()
    const g = createScrollGesture(h)
    expect(g.active).toBe(false)
    g.feed(10, 20)
    for (let i = 0; i < 5; i++) {
      vi.advanceTimersByTime(SCROLL_GESTURE_IDLE_MS - 1)
      g.feed(10 + i, 20)
    }
    expect(g.active).toBe(true)
    expect(h.log).toEqual(['retarget 10,20', 'begin'])
    vi.advanceTimersByTime(SCROLL_GESTURE_IDLE_MS - 1)
    expect(h.end).not.toHaveBeenCalled()
    vi.advanceTimersByTime(1)
    expect(h.end).toHaveBeenCalledTimes(1)
    expect(g.active).toBe(false)
  })

  it('is 150 ms', () => {
    expect(SCROLL_GESTURE_IDLE_MS).toBe(150)
  })

  it('starts over after a gap', () => {
    const h = hooks()
    const g = createScrollGesture(h)
    g.feed(1, 1)
    vi.advanceTimersByTime(SCROLL_GESTURE_IDLE_MS)
    g.feed(2, 2)
    expect(h.retarget).toHaveBeenCalledTimes(2)
    expect(h.begin).toHaveBeenCalledTimes(2)
    expect(h.end).toHaveBeenCalledTimes(1)
  })

  it('finish ends a live gesture at once, once, and does nothing otherwise', () => {
    const h = hooks()
    const g = createScrollGesture(h)
    g.finish()
    expect(h.end).not.toHaveBeenCalled()
    g.feed(1, 1)
    g.finish()
    g.finish()
    vi.advanceTimersByTime(1000)
    expect(h.end).toHaveBeenCalledTimes(1)
    expect(g.active).toBe(false)
  })
})
