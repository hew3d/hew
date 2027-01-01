import { describe, expect, it } from 'vitest'
import * as THREE from 'three'
import { insetFramingTarget } from './framingTarget'

// Decision 4: framing a box beside a covering panel must center it in the
// uncovered part whichever way up the camera is.

const WIDTH = 1200
const HEIGHT = 800
const FOV = 45
const DISTANCE = 10

/** Where the framed center lands, in canvas pixels from the left edge. */
function framedCenterX(
  eyeDir: [number, number, number],
  up: [number, number, number],
  inset: { left: number; right: number },
): number {
  const center = new THREE.Vector3(1, 2, 3)
  const dir = new THREE.Vector3(...eyeDir).normalize()
  const camera = new THREE.PerspectiveCamera(FOV, WIDTH / HEIGHT, 0.1, 100)
  camera.up.set(...up)
  camera.position.copy(center).addScaledVector(dir, DISTANCE)
  camera.lookAt(center)

  const worldPerPx = (2 * DISTANCE * Math.tan(THREE.MathUtils.degToRad(FOV) / 2)) / HEIGHT
  const target = insetFramingTarget(center, dir, camera, ((inset.right - inset.left) / 2) * worldPerPx)

  camera.position.copy(target).addScaledVector(dir, DISTANCE)
  camera.lookAt(target)
  camera.updateMatrixWorld()
  return ((center.clone().project(camera).x + 1) / 2) * WIDTH
}

describe('insetFramingTarget', () => {
  const views: Array<{ name: string; eyeDir: [number, number, number] }> = [
    { name: 'oblique', eyeDir: [1, -1, 1] },
    { name: 'front', eyeDir: [0, -1, 0] },
    { name: 'at the Top margin', eyeDir: [0, -0.001, 1] },
  ]
  const insets = [
    { left: 0, right: 400 },
    { left: 300, right: 0 },
  ]

  for (const { name, eyeDir } of views) {
    for (const up of [1, -1]) {
      for (const inset of insets) {
        it(`${name}, up ${up}, covered ${inset.left}/${inset.right}: centered in the uncovered part`, () => {
          const expected = (inset.left + (WIDTH - inset.right)) / 2
          expect(framedCenterX(eyeDir, [0, 0, up], inset)).toBeCloseTo(expected, 3)
        })
      }
    }
  }

  it('looking exactly along up, falls back to the screen right of the camera', () => {
    expect(framedCenterX([0, 0, 1], [0, 0, 1], { left: 0, right: 400 })).toBeCloseTo(400, 3)
  })

  it('leaves the center alone when nothing is covered', () => {
    expect(framedCenterX([1, -1, 1], [0, 0, -1], { left: 0, right: 0 })).toBeCloseTo(WIDTH / 2, 6)
  })
})
