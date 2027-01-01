// @vitest-environment jsdom
import { describe, expect, it } from 'vitest'
import * as THREE from 'three'
import { OrbitControls } from 'three/examples/jsm/controls/OrbitControls.js'
import { followCameraUp, isInverted, levelledUp, levelOrbitAxis, syncOrbitAxis } from './orbitAxis'
import { stopInertia } from './orbitDragSwitch'

const POLE_TILT = 0.001

function rig(up: [number, number, number], eye: [number, number, number]) {
  const camera = new THREE.PerspectiveCamera(35, 1.6, 0.1, 1000)
  camera.up.set(...up)
  camera.position.set(...eye)
  camera.lookAt(0, 0, 0)
  const controls = new OrbitControls(camera, document.createElement('canvas'))
  followCameraUp(controls)
  controls.update()
  return { camera, controls }
}

/** A purely horizontal drag, the way the die and the pointer path do it. */
function turnLeft(controls: OrbitControls, radians: number): void {
  controls.rotateLeft(radians)
  controls.update()
}

describe('orbit axis', () => {
  it('a horizontal turn keeps the eye height, though up changed after the controls were built', () => {
    // Built the way a plan scene leaves it: up = +Y, then Iso writes +Z back.
    const { camera, controls } = rig([0, 1, 0], [0, 0, 10])
    camera.up.set(0, 0, 1)
    camera.position.set(6, -6, 5)
    camera.lookAt(0, 0, 0)
    levelOrbitAxis(controls, POLE_TILT)
    const z = camera.position.z
    turnLeft(controls, 0.6)
    expect(camera.position.z).toBeCloseTo(z, 6)
    expect(Math.hypot(camera.position.x, camera.position.y)).toBeCloseTo(Math.hypot(6, 6), 6)
  })

  it('stays wrong without the follow, which is the defect', () => {
    const camera = new THREE.PerspectiveCamera(35, 1.6, 0.1, 1000)
    camera.up.set(0, 1, 0)
    camera.position.set(0, 0, 10)
    camera.lookAt(0, 0, 0)
    const controls = new OrbitControls(camera, document.createElement('canvas'))
    camera.up.set(0, 0, 1)
    camera.position.set(6, -6, 5)
    camera.lookAt(0, 0, 0)
    controls.update()
    const z = camera.position.z
    controls.rotateLeft(0.6)
    controls.update()
    expect(Math.abs(camera.position.z - z)).toBeGreaterThan(0.5)
  })

  it('syncOrbitAxis alone repairs a stale axis', () => {
    const camera = new THREE.PerspectiveCamera(35, 1.6, 0.1, 1000)
    camera.up.set(0, 1, 0)
    camera.position.set(0, 0, 10)
    const controls = new OrbitControls(camera, document.createElement('canvas'))
    camera.up.set(0, 0, 1)
    camera.position.set(6, -6, 5)
    syncOrbitAxis(controls)
    controls.update()
    const z = camera.position.z
    controls.rotateLeft(0.6)
    controls.update()
    expect(camera.position.z).toBeCloseTo(z, 6)
  })

  it('a straight-down view with up = +Y leaves the pole with its heading kept', () => {
    const { camera, controls } = rig([0, 1, 0], [0, 0, 10])
    // Screen-up on the ground is +Y, so the eye must sit south of the target.
    levelOrbitAxis(controls, POLE_TILT)
    expect(camera.up.toArray()).toEqual([0, 0, 1])
    expect(camera.position.y).toBeLessThan(0)
    expect(Math.abs(camera.position.x)).toBeLessThan(1e-9)
    const screenUp = new THREE.Vector3(0, 1, 0).applyQuaternion(camera.quaternion)
    expect(screenUp.y).toBeGreaterThan(0.999)
    expect(camera.position.distanceTo(controls.target)).toBeCloseTo(10, 9)
  })

  it('a straight-up view with up = +Y keeps its heading too', () => {
    const { camera, controls } = rig([0, 1, 0], [0, 0, -10])
    const before = new THREE.Vector3(0, 1, 0).applyQuaternion(camera.quaternion)
    levelOrbitAxis(controls, POLE_TILT)
    const after = new THREE.Vector3(0, 1, 0).applyQuaternion(camera.quaternion)
    expect(after.distanceTo(before)).toBeLessThan(0.01)
    expect(camera.position.z).toBeLessThan(0)
  })

  it('an already-level camera is left alone', () => {
    const { camera, controls } = rig([0, 0, 1], [6, -6, 5])
    const p = camera.position.clone()
    expect(levelOrbitAxis(controls, POLE_TILT)).toBe(false)
    expect(camera.position.distanceTo(p)).toBe(0)
  })
})

const MIN_POLAR = Math.atan(POLE_TILT)

/** A rig with the viewport's polar limits, which the crossing is defined by. */
function limitedRig(up: [number, number, number], eye: [number, number, number]) {
  const made = rig(up, eye)
  made.controls.minPolarAngle = MIN_POLAR
  made.controls.maxPolarAngle = Math.PI - MIN_POLAR
  made.controls.update()
  return made
}

const pendingPolar = (controls: OrbitControls): number =>
  (controls as unknown as { _sphericalDelta: THREE.Spherical })._sphericalDelta.phi

const screenRight = (camera: THREE.Camera) => new THREE.Vector3(1, 0, 0).applyQuaternion(camera.quaternion)
const screenUp = (camera: THREE.Camera) => new THREE.Vector3(0, 1, 0).applyQuaternion(camera.quaternion)

/** Angle between the eye offset and world +Z. */
const worldPolar = (camera: THREE.Camera, target: THREE.Vector3) =>
  camera.position.clone().sub(target).angleTo(new THREE.Vector3(0, 0, 1))

/**
 * Turn `total` radians about the screen's horizontal (positive = toward the
 * `up` pole, as `rotateUp`), in steps of at most `size`, then let any damping
 * tail run out. Returns the worst of each property over every frame.
 */
function turnOver(controls: OrbitControls, total: number, size: number, sideways = 0) {
  const camera = controls.object
  const count = Math.ceil(Math.abs(total) / size)
  const step = total / count
  const right0 = screenRight(camera)
  const radius = camera.position.distanceTo(controls.target)
  let prevUp = screenUp(camera)
  let prevSign = Math.sign(camera.up.z)
  const seen = {
    step: Math.abs(step),
    flips: 0,
    roll: 0,
    headingDrift: 0,
    backward: 0,
    biggestTurn: 0,
    turned: 0,
    lowestPolar: Infinity,
    highestPolar: -Infinity,
    radiusDrift: 0,
    offAxisUp: 0,
  }
  const look = () => {
    const right = screenRight(camera)
    const up = screenUp(camera)
    seen.roll = Math.max(seen.roll, Math.abs(right.z))
    seen.headingDrift = Math.max(seen.headingDrift, right.distanceTo(right0))
    const turn = Math.atan2(new THREE.Vector3().crossVectors(prevUp, up).dot(right), prevUp.dot(up))
    // A turn toward the up pole tips screen-up one way about screen-right.
    const forward = -turn * Math.sign(total)
    seen.backward = Math.max(seen.backward, -forward)
    seen.biggestTurn = Math.max(seen.biggestTurn, forward)
    seen.turned += forward
    prevUp = up
    const sign = Math.sign(camera.up.z)
    if (sign !== prevSign) seen.flips++
    prevSign = sign
    const polar = worldPolar(camera, controls.target)
    seen.lowestPolar = Math.min(seen.lowestPolar, polar)
    seen.highestPolar = Math.max(seen.highestPolar, polar)
    seen.radiusDrift = Math.max(seen.radiusDrift, Math.abs(camera.position.distanceTo(controls.target) - radius))
    seen.offAxisUp = Math.max(seen.offAxisUp, Math.hypot(camera.up.x, camera.up.y, Math.abs(camera.up.z) - 1))
  }
  for (let i = 0; i < count; i++) {
    if (sideways !== 0) controls.rotateLeft(sideways)
    controls.rotateUp(step)
    look()
  }
  for (let i = 0; i < 2000 && Math.abs(pendingPolar(controls)) > 1e-12; i++) {
    controls.update()
    look()
  }
  return seen
}

describe('orbit over the poles', () => {
  const cases = [true, false].flatMap((damping) =>
    [1, -1].flatMap((direction) => [0.0003, 0.01, 0.1, 0.4].map((size) => ({ damping, direction, size }))),
  )

  it.each(cases)(
    '720 degrees, damping $damping, direction $direction, steps of $size rad',
    ({ damping, direction, size }) => {
      const { camera, controls } = limitedRig([0, 0, 1], [6, -6, 5])
      controls.enableDamping = damping
      controls.dampingFactor = 0.08
      const total = direction * 4 * Math.PI
      const seen = turnOver(controls, total, size)
      // Both poles, twice each.
      expect(seen.flips).toBe(4)
      expect(camera.up.z).toBe(1)
      expect(seen.offAxisUp).toBeLessThan(1e-9)
      // No roll and no change of heading.
      expect(seen.roll).toBeLessThan(1e-9)
      expect(seen.headingDrift).toBeLessThan(1e-6)
      // Screen-up never jumps and never runs backwards: one frame turns it at
      // most its own step plus the width of the margin.
      expect(seen.backward).toBeLessThan(1e-7)
      expect(seen.biggestTurn).toBeLessThanOrEqual(seen.step + 2 * MIN_POLAR + 1e-7)
      expect(seen.turned).toBeGreaterThanOrEqual(4 * Math.PI - 1e-6)
      expect(seen.turned).toBeLessThanOrEqual(4 * Math.PI + 8 * MIN_POLAR + 1e-6)
      // The eye never rests inside the margin.
      expect(seen.lowestPolar).toBeGreaterThanOrEqual(MIN_POLAR - 1e-9)
      expect(seen.highestPolar).toBeLessThanOrEqual(Math.PI - MIN_POLAR + 1e-9)
      expect(seen.radiusDrift).toBeLessThan(1e-9)
    },
  )

  it.each([true, false])('a diagonal drag crosses without rolling (damping %s)', (damping) => {
    const { controls } = limitedRig([0, 0, 1], [6, -6, 5])
    controls.enableDamping = damping
    controls.dampingFactor = 0.08
    const seen = turnOver(controls, 4 * Math.PI, 0.05, 0.03)
    expect(seen.flips).toBe(4)
    expect(seen.roll).toBeLessThan(1e-9)
    expect(seen.lowestPolar).toBeGreaterThanOrEqual(MIN_POLAR - 1e-9)
    expect(seen.highestPolar).toBeLessThanOrEqual(Math.PI - MIN_POLAR + 1e-9)
  })

  it('a small drag from Top crosses over, and dragging back returns to Top', () => {
    const { camera, controls } = limitedRig([0, 0, 1], [0, -POLE_TILT * 10, 10])
    const right = screenRight(camera)
    controls.rotateUp(0.05)
    expect(camera.up.z).toBe(-1)
    expect(camera.position.y).toBeGreaterThan(0)
    expect(screenRight(camera).distanceTo(right)).toBeLessThan(1e-6)
    controls.rotateUp(-0.05)
    expect(camera.up.z).toBe(1)
    expect(camera.position.y).toBeLessThan(0)
    expect(screenRight(camera).distanceTo(right)).toBeLessThan(1e-6)
    expect(worldPolar(camera, controls.target)).toBeLessThan(0.06)
  })

  it('a drag away from the pole does not cross', () => {
    const { camera, controls } = limitedRig([0, 0, 1], [0, -POLE_TILT * 10, 10])
    controls.rotateUp(-0.05)
    expect(camera.up.z).toBe(1)
    expect(camera.position.y).toBeLessThan(0)
    expect(worldPolar(camera, controls.target)).toBeCloseTo(MIN_POLAR + 0.05, 6)
  })
})

describe('a pending coast and a programmatic pose', () => {
  // Covers only the controls: a pose written over a live coast must be
  // preceded by `stopInertia`. It does not cover that each programmatic
  // site in Viewport.tsx calls it (orbit-coast-pose.spec.ts does, for two).
  function coasting() {
    const { camera, controls } = limitedRig([0, 0, 1], [6, -6, 5])
    controls.enableDamping = true
    controls.dampingFactor = 0.08
    controls.rotateUp(3) // toward the top pole, most of it still pending
    const topPose = () => {
      camera.up.set(0, 0, 1)
      camera.position.set(0, -POLE_TILT * 10, 10)
      camera.lookAt(controls.target)
    }
    return { camera, controls, topPose }
  }

  it('left pending, the coast carries the posed camera over the pole', () => {
    const { camera, controls, topPose } = coasting()
    topPose()
    controls.update()
    expect(camera.up.z).toBe(-1)
  })

  it('cleared first, the pose stands', () => {
    const { camera, controls, topPose } = coasting()
    topPose()
    stopInertia(controls)
    controls.update()
    expect(camera.up.z).toBe(1)
    expect(camera.position.x).toBeCloseTo(0, 9)
    expect(camera.position.y).toBeLessThan(0)
  })
})

describe('levelling an inverted view', () => {
  it.each([1, -1])('a level up of sign %s is left alone', (sign) => {
    const { camera, controls } = rig([0, 0, sign], [6, -6, 5])
    const position = camera.position.clone()
    const quaternion = camera.quaternion.clone()
    expect(levelOrbitAxis(controls, POLE_TILT)).toBe(false)
    expect(camera.up.z).toBe(sign)
    expect(camera.position.distanceTo(position)).toBe(0)
    expect(camera.quaternion.angleTo(quaternion)).toBeLessThan(1e-6)
  })

  it('an oblique inverted up levels to -Z', () => {
    const { camera, controls } = rig([0.2, 0.1, -0.97], [6, -6, 5])
    expect(levelOrbitAxis(controls, POLE_TILT)).toBe(true)
    expect(camera.up.x).toBeCloseTo(0, 12)
    expect(camera.up.y).toBeCloseTo(0, 12)
    expect(camera.up.z).toBe(-1)
  })

  it.each([
    { name: 'straight down', z: 10, eyeSide: 1 },
    { name: 'straight up', z: -10, eyeSide: -1 },
  ])('$name with an inverted up keeps its heading', ({ z, eyeSide }) => {
    // Screen-up on the ground is +Y, as for the upright cases above, but the
    // stored up points partly downward.
    const { camera, controls } = rig([0, 0.8, -0.6], [0, 0, z])
    levelOrbitAxis(controls, POLE_TILT)
    expect(camera.up.z).toBe(-1)
    expect(Math.sign(camera.position.y)).toBe(eyeSide)
    expect(Math.abs(camera.position.x)).toBeLessThan(1e-9)
    expect(screenUp(camera).y).toBeGreaterThan(0.999)
    expect(camera.position.distanceTo(controls.target)).toBeCloseTo(10, 9)
  })

  it('an up whose z is a hair below zero counts as +Z', () => {
    const { camera, controls } = rig([0, 1, -1e-9], [0, 0, 10])
    levelOrbitAxis(controls, POLE_TILT)
    expect(camera.up.z).toBe(1)
    expect(camera.position.y).toBeLessThan(0)
  })
})

describe('levelledUp', () => {
  const pitched = (up: [number, number, number]) => levelledUp([6, -6, 5], [0, 0, 0], up)

  it('keeps the sign of up for a pitched view', () => {
    expect(pitched([0, 0, 1])[2]).toBe(1)
    expect(pitched([0.3, 0.1, 0.9])[2]).toBe(1)
    expect(pitched([0, 0, -1])[2]).toBe(-1)
    expect(pitched([0.3, 0.1, -0.9])[2]).toBe(-1)
    expect(Math.hypot(pitched([0.3, 0.1, -0.9])[0], pitched([0.3, 0.1, -0.9])[1])).toBe(0)
  })

  it('counts an up with z near zero as +Z', () => {
    expect(pitched([1, 0, 0])[2]).toBe(1)
    expect(pitched([1, 0, -1e-9])[2]).toBe(1)
  })

  it('keeps the stored up of a straight-down or straight-up view', () => {
    expect(levelledUp([0, 0, 10], [0, 0, 0], [0, 1, 0])).toEqual([0, 1, 0])
    expect(levelledUp([0, 0, -10], [0, 0, 0], [0, 1, 0])).toEqual([0, 1, 0])
  })
})

describe('the sign of an up that is not square to the view', () => {
  // Screen-up here is (0, .707, .707): upright, though up.z is negative.
  const eye: [number, number, number] = [0, -5, 5]
  const up: [number, number, number] = [0, 1, -0.1]

  it('a saved pose levels to +Z', () => {
    expect(levelledUp(eye, [0, 0, 0], up)).toEqual([0, 0, 1])
  })

  it('the next orbit levels to +Z as well', () => {
    const { camera, controls } = rig(up, eye)
    levelOrbitAxis(controls, POLE_TILT)
    expect(camera.up.toArray()).toEqual([0, 0, 1])
  })
})

describe('isInverted', () => {
  it('a pitched view with up -Z is inverted', () => {
    expect(isInverted([0, 0, -1], [1, 0, 1])).toBe(true)
  })

  it('an inverted oblique view with a heading in its up is inverted', () => {
    expect(isInverted([0.3, 0, -1], [1, 0.5, 1])).toBe(true)
  })

  it('a straight-down view with up (0,1,0) is not inverted', () => {
    expect(isInverted([0, 1, 0], [0, 0, -10])).toBe(false)
  })

  it('an upright pitched view is not inverted', () => {
    expect(isInverted([0, 0, 1], [1, 0.5, -1])).toBe(false)
  })
})

describe('a horizontal drag, upright and inverted', () => {
  // The drag turns the side of the model facing the eye with the pointer,
  // whichever way up the view is; what lies behind the pivot goes the other way.
  const screenMove = (up: 1 | -1, depth: number): number => {
    const { camera, controls } = rig([0, 0, up], [6, -6, 5])
    // `depth` of the way from the pivot to the eye.
    const point = camera.position.clone().multiplyScalar(depth)
    camera.updateMatrixWorld()
    const before = point.clone().project(camera).x
    // A drag to the right, as OrbitControls and the die turn it.
    turnLeft(controls, 0.2)
    camera.updateMatrixWorld()
    expect(camera.up.z).toBe(up)
    return point.clone().project(camera).x - before
  }

  it.each([
    ['upright', 1],
    ['inverted', -1],
  ] as const)('%s: a drag to the right carries the near side right', (_name, up) => {
    expect(screenMove(up, 0.3)).toBeGreaterThan(0.01)
    expect(screenMove(up, -0.3)).toBeLessThan(-0.01)
  })
})
