import { BoxGeometry, BufferGeometry, Float32BufferAttribute, Matrix4 } from 'three'
import { beforeAll, describe, expect, it } from 'vitest'
import type { V3 } from '../tools/cameraWalkMath'
import type { FlyKey } from './flyNavigation'
import { FirstPersonNavigation, initFirstPersonPhysics } from './firstPersonNavigation'

beforeAll(initFirstPersonPhysics)

function quad(vertices: number[]): BufferGeometry {
  return new BufferGeometry()
    .setAttribute('position', new Float32BufferAttribute(vertices, 3))
    .setIndex([0, 1, 2, 0, 2, 3])
}

describe('first-person collision movement', () => {
  it('nudges feet out of the floor without moving the eye above a low ceiling', () => {
    const navigation = new FirstPersonNavigation()
    const floor = new BoxGeometry(4, 4, 0.2)
    const ceiling = new BoxGeometry(4, 4, 0.2)
    const tallObject = new BoxGeometry(2, 2, 12)
    try {
      const eye: V3 = [0, 0, 1.649]
      navigation.updateSurfaces((add) => {
        add(floor, new Matrix4().makeTranslation(0, 0, -0.1))
        add(ceiling, new Matrix4().makeTranslation(0, 0, 2.6))
        add(tallObject, new Matrix4().makeTranslation(10, 0, 6))
      }, eye)
      const spawn = navigation.spawn(eye)
      expect(spawn?.slice(0, 2)).toEqual([0, 0])
      expect(spawn?.[2]).toBeGreaterThanOrEqual(1.65)
      expect(spawn?.[2]).toBeLessThan(1.66)
    } finally {
      navigation.dispose()
    }
  })

  it('nudges the head below the ceiling when lowering the eye clears the capsule', () => {
    const navigation = new FirstPersonNavigation()
    const ceiling = new BoxGeometry(4, 4, 0.2)
    try {
      const eye: V3 = [0, 0, 2.351]
      navigation.updateSurfaces((add) => {
        add(ceiling, new Matrix4().makeTranslation(0, 0, 2.6))
      }, eye)
      const spawn = navigation.spawn(eye)
      expect(spawn?.slice(0, 2)).toEqual([0, 0])
      expect(spawn?.[2]).toBeGreaterThan(2.34)
      expect(spawn?.[2]).toBeLessThanOrEqual(2.35)
    } finally {
      navigation.dispose()
    }
  })

  it('can raise the eye more than half a meter to clear a floor', () => {
    const navigation = new FirstPersonNavigation()
    const floor = quad([-2, -2, 0, 2, -2, 0, 2, 2, 0, -2, 2, 0])
    try {
      const eye: V3 = [0, 0, 0.9]
      navigation.updateSurfaces((add) => add(floor, new Matrix4()), eye)
      const spawn = navigation.spawn(eye)
      expect(spawn?.[2]).toBeGreaterThanOrEqual(1.65)
      expect(spawn?.[2]).toBeLessThan(1.66)
    } finally {
      navigation.dispose()
    }
  })

  it('cannot spawn by moving vertically when the capsule overlaps a tall wall', () => {
    const navigation = new FirstPersonNavigation()
    const wall = quad([0, -2, 0, 0, 2, 0, 0, 2, 4, 0, -2, 4])
    try {
      const eye: V3 = [-0.1, 0, 2]
      navigation.updateSurfaces((add) => add(wall, new Matrix4()), eye)
      expect(navigation.spawn(eye)).toBeNull()
    } finally {
      navigation.dispose()
    }
  })

  it('falls from the current view onto the highest floor underneath it', () => {
    const navigation = new FirstPersonNavigation()
    try {
      const floor = quad([-5, -5, 0, 5, -5, 0, 5, 5, 0, -5, 5, 0])
      const start: V3 = [0, 0, 12]
      navigation.updateSurfaces((add) => {
        add(floor, new Matrix4().makeTranslation(0, 0, 3))
        add(floor, new Matrix4().makeScale(-1, 1, 1).setPosition(0, 0, 6))
      }, start)
      expect(navigation.spawn(start)).toEqual(start)
      const firstStep = navigation.step(1 / 60, 0, new Set(), false)
      expect(firstStep[2]).toBeLessThan(12)
      expect(firstStep[2]).toBeGreaterThan(11)
      let eye = firstStep
      for (let i = 0; i < 180; i++) eye = navigation.step(1 / 60, 0, new Set(), false)
      expect(eye[2]).toBeCloseTo(7.655, 2)
    } finally {
      navigation.dispose()
    }
  })

  it('falls after stepping off a platform with no further input', () => {
    const navigation = new FirstPersonNavigation()
    try {
      const platform = quad([-2, -2, 2, 0, -2, 2, 0, 2, 2, -2, 2, 2])
      const start: V3 = [-0.5, 0, 3.655]
      navigation.updateSurfaces((add) => add(platform, new Matrix4()), start)
      navigation.spawn(start)
      let eye = start
      for (let i = 0; i < 32; i++) eye = navigation.step(1 / 60, 0, new Set(['forward']), false)
      expect(eye[0]).toBeGreaterThan(0.3)
      for (let i = 0; i < 120; i++) eye = navigation.step(1 / 60, 0, new Set(), false)
      expect(eye[2]).toBeCloseTo(1.655, 2)
    } finally {
      navigation.dispose()
    }
  })

  it.each([
    { height: 0.5, climbs: true },
    { height: 0.55, climbs: false },
  ])('handles a $height m step', ({ height, climbs }) => {
    const navigation = new FirstPersonNavigation()
    try {
      const step = new BoxGeometry(4, 4, height)
      const start: V3 = [-1, 0, 1.655]
      navigation.updateSurfaces((add) => {
        add(step, new Matrix4().makeTranslation(2, 0, height / 2))
      }, start)
      expect(navigation.spawn(start)).toEqual(start)
      let eye = start
      for (let i = 0; i < 120; i++) eye = navigation.step(1 / 60, 0, new Set(['forward']), false)
      if (climbs) {
        expect(eye[0]).toBeGreaterThan(1)
        expect(eye[2]).toBeCloseTo(1.655 + height, 2)
      } else {
        expect(eye[0]).toBeCloseTo(-0.230, 1)
        expect(eye[2]).toBeCloseTo(1.655, 2)
      }
    } finally {
      navigation.dispose()
    }
  })

  it.each([
    { ceiling: false, expectedRise: 0.9 },
    { ceiling: true, expectedRise: 0.25 },
  ])('jumps once and lands again (ceiling: $ceiling)', ({ ceiling, expectedRise }) => {
    const navigation = new FirstPersonNavigation()
    try {
      const start: V3 = [0, 0, 1.655]
      navigation.updateSurfaces((add) => {
        if (ceiling) {
          add(quad([-3, -3, 2.06, 3, -3, 2.06, 3, 3, 2.06, -3, 3, 2.06]), new Matrix4())
        }
      }, start)
      navigation.spawn(start)
      const held = new Set<FlyKey>()
      navigation.step(1 / 60, 0, held, false)
      navigation.requestJump()
      let eye = navigation.step(1 / 60, 0, held, false)
      let peak = eye[2]
      for (let i = 0; i < 80; i++) {
        if (i === 4) navigation.requestJump()
        eye = navigation.step(1 / 60, 0, held, false)
        peak = Math.max(peak, eye[2])
      }
      expect(peak - start[2]).toBeCloseTo(expectedRise, 1)
      expect(eye[2]).toBeCloseTo(start[2], 2)
    } finally {
      navigation.dispose()
    }
  })

  it('jumps while walking onto a platform above the autostep limit', () => {
    const navigation = new FirstPersonNavigation()
    try {
      const platform = new BoxGeometry(4, 4, 0.75)
      const start: V3 = [-0.75, 0, 1.655]
      navigation.updateSurfaces((add) => {
        add(platform, new Matrix4().makeTranslation(2, 0, 0.375))
      }, start)
      navigation.spawn(start)
      navigation.step(1 / 60, 0, new Set(), false)
      navigation.requestJump()
      let eye = start
      for (let i = 0; i < 80; i++) eye = navigation.step(1 / 60, 0, new Set(['forward']), false)
      expect(eye[0]).toBeGreaterThan(0.5)
      expect(eye[2]).toBeCloseTo(2.405, 2)
    } finally {
      navigation.dispose()
    }
  })

  it('crouches under a low ceiling and stands once clear after releasing C', () => {
    const navigation = new FirstPersonNavigation()
    try {
      const ceiling = new BoxGeometry(2, 4, 0.2)
      const start: V3 = [-1, 0, 1.655]
      navigation.updateSurfaces((add) => {
        add(ceiling, new Matrix4().makeTranslation(1, 0, 1.5))
      }, start)
      navigation.spawn(start)
      const forward = new Set<FlyKey>(['forward'])
      let eye = start
      for (let i = 0; i < 60; i++) eye = navigation.step(1 / 60, 0, forward, false)
      expect(eye[0]).toBeLessThan(0)
      const standingHeight = eye[2]
      eye = navigation.step(1 / 60, 0, forward, false, true)
      expect(eye[2]).toBeLessThan(standingHeight)
      expect(eye[2]).toBeGreaterThan(1.055)
      for (let i = 0; i < 70; i++) eye = navigation.step(1 / 60, 0, forward, true, true)
      expect(eye[0]).toBeGreaterThan(0.5)
      expect(eye[0]).toBeLessThan(1.5)
      expect(eye[2]).toBeCloseTo(1.055, 2)

      for (let i = 0; i < 30; i++) eye = navigation.step(1 / 60, 0, new Set(), false)
      expect(eye[2]).toBeCloseTo(1.055, 2)

      for (let i = 0; i < 120; i++) eye = navigation.step(1 / 60, 0, forward, false)
      expect(eye[0]).toBeGreaterThan(2.3)
      expect(eye[2]).toBeCloseTo(1.655, 2)
    } finally {
      navigation.dispose()
    }
  })

  it('stops a sprint at a transformed thin wall from either side', () => {
    const navigation = new FirstPersonNavigation()
    try {
      const wall = quad([0, -5, 0, 0, 5, 0, 0, 5, 3, 0, -5, 3])
      navigation.updateSurfaces((add) => {
        add(wall, new Matrix4().makeTranslation(2, 0, 0))
      }, [0, 0, 2])
      for (const [x, yaw] of [[0, 0], [4, Math.PI]]) {
        const start: V3 = [x, 0, 2]
        expect(navigation.spawn(start)).toEqual(start)
        let eye = start
        for (let i = 0; i < 45; i++) eye = navigation.step(1 / 60, yaw, new Set(['forward']), true)
        expect(eye[0]).toBeCloseTo(x < 2 ? 1.770 : 2.230, 2)
      }
    } finally {
      navigation.dispose()
    }
  })
})
