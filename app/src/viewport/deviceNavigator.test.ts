// @vitest-environment jsdom
/**
 * The navigator at its interface: reports in, camera steps out, over a stand-in
 * view. When a gesture starts and stops, where the pivot goes, and what it
 * leaves alone.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { AT_REST, type SixAxisMotion, type V3 } from '../input/navigationDevice'
import { PIVOT_HOLD_MS, createDeviceNavigator, type NavigatedView } from './deviceNavigator'
import type { SixAxisStep } from './sixAxisNavigation'

const PAN: SixAxisMotion = { t: [200, 0, 0], r: [0, 0, 0] }
const ROLL: SixAxisMotion = { t: [0, 0, 0], r: [0, 200, 0] }

function rig(over: Partial<NavigatedView> = {}) {
  const state = {
    free: true,
    face: null as V3 | null,
    eye: [0, -10, 5] as V3,
    target: [0, 0, 0] as V3,
    up: [0, 0, 1] as V3,
    steps: [] as SixAxisStep[],
    pivots: [] as (V3 | null)[],
    levels: [] as boolean[],
    begun: 0,
    aimed: 0,
    lockHorizon: true,
    off: false,
  }
  const view: NavigatedView = {
    free: () => state.free,
    staysLevel: () => false,
    begin: () => void state.begun++,
    aimAtCenter: () => {
      state.aimed++
      return state.face
    },
    read: (level) => {
      state.levels.push(level)
      return { eye: state.eye, target: state.target, scale: 4, up: state.up, right: [1, 0, 0] }
    },
    apply: (step) => {
      state.steps.push(step)
      state.eye = step.eye
      state.target = step.target
      state.up = step.up
    },
    showPivot: (pivot) => void state.pivots.push(pivot),
    ...over,
  }
  const navigator = createDeviceNavigator(view, () => ({
    lockHorizon: state.lockHorizon,
    shape: (m) => (state.off ? AT_REST : m),
  }))
  return { state, navigator }
}

beforeEach(() => vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'requestAnimationFrame', 'cancelAnimationFrame', 'performance'] }))
afterEach(() => vi.useRealTimers())

/** Runs `frames` animation frames. */
const run = (frames = 3) => vi.advanceTimersByTime(16 * frames)

describe('a gesture', () => {
  it('moves the view each frame while the cap is deflected, and stops when it comes to rest', () => {
    const { state, navigator } = rig()
    navigator.motion(PAN)
    expect(navigator.moving).toBe(true)
    run()
    const moved = state.steps.length
    expect(moved).toBeGreaterThan(1)
    expect(state.begun).toBe(1)
    navigator.motion(AT_REST)
    run()
    expect(state.steps.length).toBeLessThanOrEqual(moved)
    expect(navigator.moving).toBe(false)
  })

  it('does not start, nor look for a face, while the view is not free', () => {
    const { state, navigator } = rig()
    state.free = false
    navigator.motion(PAN)
    run()
    expect(navigator.moving).toBe(false)
    expect([state.begun, state.aimed, state.steps.length]).toEqual([0, 0, 0])
  })

  it('stops when the view stops being free, and starts again on the next report', () => {
    const { state, navigator } = rig()
    navigator.motion(PAN)
    run()
    state.free = false
    run()
    const moved = state.steps.length
    run()
    expect(state.steps.length).toBe(moved)
    state.free = true
    navigator.motion(PAN)
    run()
    expect(state.steps.length).toBeGreaterThan(moved)
  })

  it('does nothing for a report the settings shape to rest', () => {
    const { state, navigator } = rig()
    state.off = true
    navigator.motion(PAN)
    run()
    expect(state.steps).toEqual([])
    expect(state.aimed).toBe(0)
  })

  it('rolls only with the horizon free', () => {
    const locked = rig()
    locked.navigator.motion(ROLL)
    run()
    expect(locked.state.up).toEqual([0, 0, 1])
    expect(locked.state.levels.every(Boolean)).toBe(true)
    const free = rig()
    free.state.lockHorizon = false
    free.navigator.motion(ROLL)
    run()
    expect(Math.abs(free.state.up[0])).toBeGreaterThan(1e-3)
  })

  it('keeps the horizon level for a tool that needs it, whatever the setting', () => {
    const { state, navigator } = rig({ staysLevel: () => true })
    state.lockHorizon = false
    navigator.motion(ROLL)
    run()
    expect(state.up).toEqual([0, 0, 1])
  })
})

describe('the pivot', () => {
  it('goes to the face at the middle of the view when a gesture starts', () => {
    const { state, navigator } = rig()
    state.face = [1, 2, 3]
    navigator.motion(PAN)
    run()
    expect(state.pivots.at(-1)).toEqual([1, 2, 3])
  })

  it('is the look-at point until a face is found, and the pan does not carry it along', () => {
    const { state, navigator } = rig()
    navigator.motion(PAN)
    run(6)
    expect(state.target[0]).not.toBe(0)
    expect(state.pivots.at(-1)).toEqual([0, 0, 0])
  })

  it('is held for a moment after the view stops, then let go', () => {
    const { state, navigator } = rig()
    state.face = [1, 2, 3]
    navigator.motion(PAN)
    run()
    navigator.motion(AT_REST)
    // A new gesture within the hold keeps the pivot, whatever is at the middle now.
    state.face = [9, 9, 9]
    vi.advanceTimersByTime(PIVOT_HOLD_MS / 2)
    navigator.motion(PAN)
    run()
    expect(state.pivots.at(-1)).toEqual([1, 2, 3])
    navigator.motion(AT_REST)
    vi.advanceTimersByTime(PIVOT_HOLD_MS + 50)
    expect(state.pivots.at(-1)).toBeNull()
    navigator.motion(PAN)
    run()
    expect(state.pivots.at(-1)).toEqual([9, 9, 9])
  })

  it('stays where it was when there is no face at the middle', () => {
    const { state, navigator } = rig()
    state.face = [1, 2, 3]
    navigator.motion(PAN)
    run()
    navigator.motion(AT_REST)
    vi.advanceTimersByTime(PIVOT_HOLD_MS + 50)
    state.face = null
    navigator.motion(PAN)
    run()
    expect(state.pivots.at(-1)).toEqual([1, 2, 3])
  })

  it('is forgotten with the document it was on', () => {
    const { state, navigator } = rig()
    state.face = [1, 2, 3]
    navigator.motion(PAN)
    run()
    navigator.motion(AT_REST)
    navigator.reset()
    expect(state.pivots.at(-1)).toBeNull()
    state.face = null
    state.target = [5, 5, 5]
    navigator.motion(PAN)
    run(1)
    expect(state.pivots.at(-1)).toEqual([5, 5, 5])
  })
})
