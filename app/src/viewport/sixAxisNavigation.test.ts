import { describe, expect, it } from 'vitest'
import {
  MAX_FRAME_MS,
  MIN_POLE_ANGLE_RAD,
  ROTATE_RATE,
  isAtRest,
  sixAxisStep as step,
  type SixAxisPose,
} from './sixAxisNavigation'
import type { SixAxisMotion, V3 } from '../input/navigationDevice'

const UP: V3 = [0, 0, 1]
/** The horizon locked, from a camera whose screen-right is `right`. */
function sixAxisStep(p: SixAxisPose, m: SixAxisMotion, dt: number, r: V3) {
  return step(p, m, dt, { up: UP, right: r }, true)
}

/** A deflection about as far as spacenavd reports at its defaults. */
const FULL = 350

const still: SixAxisMotion = { t: [0, 0, 0], r: [0, 0, 0] }
/** The eye 10 m south of the origin, 5 m up, looking at the origin. */
const pose: SixAxisPose = { eye: [0, -10, 5], target: [0, 0, 0], scale: 4 }
const right: V3 = [1, 0, 0]

function dist(a: V3, b: V3): number {
  return Math.hypot(a[0] - b[0], a[1] - b[1], a[2] - b[2])
}
function polar(eye: V3, target: V3): number {
  const d = [eye[0] - target[0], eye[1] - target[1], eye[2] - target[2]]
  return Math.acos(d[2] / Math.hypot(d[0], d[1], d[2]))
}

describe('sixAxisStep', () => {
  it('leaves the view alone with the cap at rest', () => {
    const s = sixAxisStep(pose, still, 16, right)
    expect(s.eye).toEqual(pose.eye)
    expect(s.target).toEqual(pose.target)
    expect(s.zoomFactor).toBe(1)
    expect(isAtRest(still)).toBe(true)
  })

  it('turns the camera opposite a clockwise twist, about Z through the pivot', () => {
    // A clockwise twist seen from above is negative about +Z: the model
    // turns clockwise, so the camera orbits counterclockwise.
    const s = sixAxisStep(pose, { t: [0, 0, 0], r: [0, 0, -FULL] }, 100, right)
    expect(s.target).toEqual([0, 0, 0])
    expect(dist(s.eye, s.target)).toBeCloseTo(dist(pose.eye, pose.target), 9)
    expect(s.eye[2]).toBeCloseTo(5, 9)
    // Counterclockwise from the south moves the eye toward +X.
    expect(s.eye[0]).toBeGreaterThan(0)
  })

  it('lowers the eye on a forward tilt and stops short of the pole', () => {
    const forward: SixAxisMotion = { t: [0, 0, 0], r: [-FULL, 0, 0] }
    const s = sixAxisStep(pose, forward, 50, right)
    expect(polar(s.eye, s.target)).toBeGreaterThan(polar(pose.eye, pose.target))
    // Tilting back for a long time stops just short of straight down.
    let p = pose
    for (let i = 0; i < 200; i++) {
      const st = sixAxisStep(p, { t: [0, 0, 0], r: [FULL, 0, 0] }, 50, right)
      p = { ...p, eye: st.eye, target: st.target }
    }
    expect(polar(p.eye, p.target)).toBeCloseTo(MIN_POLE_ANGLE_RAD, 6)
  })

  it('ignores the roll', () => {
    const s = sixAxisStep(pose, { t: [0, 0, 0], r: [0, FULL, 0] }, 50, right)
    expect(s.eye[0]).toBeCloseTo(pose.eye[0], 12)
    expect(s.eye[1]).toBeCloseTo(pose.eye[1], 12)
    expect(s.eye[2]).toBeCloseTo(pose.eye[2], 12)
  })

  it('closes in when the cap is pulled toward the user, and backs off when pushed away', () => {
    const d0 = dist(pose.eye, pose.target)
    const pull = sixAxisStep(pose, { t: [0, FULL, 0], r: [0, 0, 0] }, 50, right)
    expect(dist(pull.eye, pull.target)).toBeLessThan(d0)
    expect(pull.zoomFactor).toBeLessThan(1)
    const push = sixAxisStep(pose, { t: [0, -FULL, 0], r: [0, 0, 0] }, 50, right)
    expect(dist(push.eye, push.target)).toBeGreaterThan(d0)
    expect(push.zoomFactor).toBeGreaterThan(1)
  })

  it('pans the camera and the look-at point together, opposite the cap', () => {
    const s = sixAxisStep(pose, { t: [FULL, 0, 0], r: [0, 0, 0] }, 50, right)
    // The model moves right, so the camera moves left (-X here).
    expect(s.target[0]).toBeLessThan(0)
    expect(s.eye[0] - s.target[0]).toBeCloseTo(pose.eye[0] - pose.target[0], 12)
    expect(s.eye[1] - s.target[1]).toBeCloseTo(pose.eye[1] - pose.target[1], 12)
    expect(s.eye[2] - s.target[2]).toBeCloseTo(pose.eye[2] - pose.target[2], 12)
    // Pushing the cap down moves the camera up.
    const down = sixAxisStep(pose, { t: [0, 0, -FULL], r: [0, 0, 0] }, 50, right)
    expect(down.target[2]).toBeGreaterThan(0)
  })

  it('moves a stalled frame no further than a capped one', () => {
    const m: SixAxisMotion = { t: [FULL, 0, 0], r: [0, 0, 0] }
    const capped = sixAxisStep(pose, m, MAX_FRAME_MS, right)
    const stalled = sixAxisStep(pose, m, 5000, right)
    expect(stalled.target).toEqual(capped.target)
  })

  it('works looking straight down, from the given right axis', () => {
    const top: SixAxisPose = { eye: [0, 0, 10], target: [0, 0, 0], scale: 4 }
    const s = sixAxisStep(top, { t: [FULL, 0, 0], r: [0, 0, 0] }, 50, right)
    expect(s.target[0]).toBeLessThan(0)
    expect(Number.isFinite(s.eye[0]) && Number.isFinite(s.eye[1]) && Number.isFinite(s.eye[2])).toBe(true)
  })
})

describe('device units', () => {
  it('go in linearly and unclamped', () => {
    // Twice the deflection turns twice as far, past the usual ±350 too.
    const turn = (rz: number) => {
      const st = sixAxisStep(pose, { t: [0, 0, 0], r: [0, 0, rz] }, 10, right)
      return Math.atan2(st.eye[0], -st.eye[1])
    }
    expect(turn(-2 * FULL)).toBeCloseTo(2 * turn(-FULL), 9)
    expect(turn(-FULL)).toBeCloseTo(FULL * ROTATE_RATE * 0.01, 9)
  })
})

describe('the horizon option', () => {
  // Locked or free, the same input moves at the same speed: the option
  // decides how the view turns, never how strongly.
  const twist: SixAxisMotion = { t: [0, 0, 0], r: [0, 0, 175] }
  const pan: SixAxisMotion = { t: [175, 0, 0], r: [0, 0, 0] }
  const zoom: SixAxisMotion = { t: [0, 175, 0], r: [0, 0, 0] }
  const level: SixAxisPose = { eye: [0, -10, 0], target: [0, 0, 0], scale: 4 }
  const cam = { up: UP, right }

  it('turns, pans, and zooms alike from a level view', () => {
    for (const input of [twist, pan, zoom]) {
      const a = step(level, input, 50, cam, true)
      const b = step(level, input, 50, cam, false)
      for (let i = 0; i < 3; i++) {
        expect(b.eye[i]).toBeCloseTo(a.eye[i], 12)
        expect(b.target[i]).toBeCloseTo(a.target[i], 12)
      }
      expect(b.zoomFactor).toBeCloseTo(a.zoomFactor, 12)
    }
  })

  it('rolls the view only when the horizon is free', () => {
    const roll: SixAxisMotion = { t: [0, 0, 0], r: [0, 175, 0] }
    expect(step(level, roll, 50, cam, true).up).toEqual(UP)
    const free = step(level, roll, 50, cam, false).up
    expect(Math.abs(free[0])).toBeGreaterThan(1e-3)
  })
})

describe('the poles, horizon locked', () => {
  const cam = { up: UP, right }
  /** The Top view: nearer the pole than a tilt may go. */
  const top: SixAxisPose = { eye: [0, -0.01, 10], target: [0, 0, 0], scale: 4 }

  it('a pan from the Top view leaves the polar angle alone', () => {
    const s = step(top, { t: [FULL, 0, FULL], r: [0, 0, 0] }, 50, cam, true)
    expect(polar(s.eye, s.target)).toBeCloseTo(polar(top.eye, top.target), 12)
    expect(dist(s.target, top.target)).toBeGreaterThan(0.01)
  })

  it('a tilt still leaves the Top view, and cannot go further into the pole', () => {
    const away = step(top, { t: [0, 0, 0], r: [-FULL, 0, 0] }, 50, cam, true)
    expect(polar(away.eye, away.target)).toBeGreaterThan(polar(top.eye, top.target))
    const into = step(top, { t: [0, 0, 0], r: [FULL, 0, 0] }, 50, cam, true)
    expect(polar(into.eye, into.target)).toBeCloseTo(polar(top.eye, top.target), 12)
  })

  it('a view that is upside down stays so, and turns the way the cap does', () => {
    const under = { up: [0, 0, -1] as V3, right: [-1, 0, 0] as V3 }
    const s = step(pose, { t: [0, 0, 0], r: [0, 0, -FULL] }, 100, under, true)
    expect(s.up).toEqual([0, 0, -1])
    expect(s.eye[2]).toBeCloseTo(pose.eye[2], 9)
    // About the view's own vertical: the other way round the world's.
    expect(s.eye[0]).toBeLessThan(0)
  })
})

describe('a parallel view', () => {
  const parallel: SixAxisPose = { ...pose, parallel: true }
  for (const lock of [true, false]) {
    it(`zooms by its height alone, horizon ${lock ? 'locked' : 'free'}`, () => {
      const s = step(parallel, { t: [0, FULL, 0], r: [0, 0, 0] }, 50, { up: UP, right }, lock)
      expect(s.zoomFactor).toBeLessThan(1)
      expect(s.eye).toEqual(parallel.eye)
      expect(s.target).toEqual(parallel.target)
    })
  }
})
