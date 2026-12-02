// @vitest-environment jsdom
import { describe, expect, it } from 'vitest'
import * as THREE from 'three'
import { OrbitControls } from 'three/examples/jsm/controls/OrbitControls.js'
import { followCameraUp, levelOrbitAxis, syncOrbitAxis } from './orbitAxis'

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
