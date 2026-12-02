import * as THREE from 'three'
import type { OrbitControls } from 'three/examples/jsm/controls/OrbitControls.js'

/**
 * Keeping OrbitControls' turning axis honest.
 *
 * OrbitControls turns the camera about `camera.up`, but it reads that axis
 * ONCE, in its constructor (`_quat`, the rotation taking `up` to +Y).
 * Anything that changes `camera.up` afterwards, or rebuilds the controls
 * while `up` is something other than +Z (a plan scene stores `up = +Y`,
 * and a projection change rebuilds the controls on the spot), leaves the
 * controls turning about the old axis for good. Orbiting then climbs and
 * swings instead of turning about the vertical, and neither Iso nor Home
 * repaired it, because they only wrote `camera.up` back.
 *
 * Two pieces fix that:
 *
 * - {@link followCameraUp} makes every `controls.update()` first refresh
 *   `_quat` from the camera's current `up`, so the two cannot disagree.
 * - {@link levelOrbitAxis}, run when an orbit gesture starts, puts `up`
 *   back on world +Z. A view that looks straight down or up keeps a
 *   stored `up` only because it fixes the view's heading; leaving the
 *   pole turns that heading into a tiny, equivalent tilt of the eye.
 */

interface ControlsInternals {
  _quat: THREE.Quaternion
  _quatInverse: THREE.Quaternion
}

const WORLD_Y = new THREE.Vector3(0, 1, 0)
const WORLD_UP = new THREE.Vector3(0, 0, 1)

/** Point the controls' turning axis at the camera's present `up`. */
export function syncOrbitAxis(controls: OrbitControls): void {
  const internals = controls as unknown as ControlsInternals
  if (internals._quat === undefined || internals._quatInverse === undefined) return
  internals._quat.setFromUnitVectors(controls.object.up, WORLD_Y)
  internals._quatInverse.copy(internals._quat).invert()
}

/**
 * Make `controls.update()` refresh the turning axis first, for the life of
 * this instance. Idempotent.
 */
export function followCameraUp(controls: OrbitControls): void {
  const marked = controls as OrbitControls & { __followsCameraUp?: boolean }
  if (marked.__followsCameraUp === true) return
  marked.__followsCameraUp = true
  const update = controls.update.bind(controls)
  controls.update = (deltaTime?: number | null): boolean => {
    syncOrbitAxis(controls)
    return update(deltaTime)
  }
}

/**
 * Put the camera's `up` on world +Z without changing what it looks at.
 * An oblique view stored with some other `up` is rolled to world-up: Hew's
 * cameras never roll, and turning about that other axis was the defect.
 * `poleTilt` is the horizontal-to-vertical ratio of the eye offset below
 * which a view counts as straight down or up; such a view's heading comes
 * from `up`, so it is carried over as a `poleTilt` tilt of the eye (the
 * same pose the Top and Bottom standard views bake in). Returns whether
 * anything changed.
 */
export function levelOrbitAxis(controls: OrbitControls, poleTilt: number): boolean {
  const camera = controls.object
  const up = camera.up
  const levelled = up.x === 0 && up.y === 0 && up.z === 1
  if (!levelled) {
    const offset = camera.position.clone().sub(controls.target)
    const dist = offset.length()
    const horizontal = Math.hypot(offset.x, offset.y)
    const heading = new THREE.Vector2(up.x, up.y)
    if (dist > 0 && horizontal / dist < 0.0316 && heading.lengthSq() > 1e-12) {
      // Straight down: the screen's top points along `up`, so the eye sits
      // on the opposite side. Straight up it is the other way round.
      heading.normalize()
      const side = offset.z >= 0 ? -1 : 1
      camera.position.set(
        controls.target.x + side * heading.x * poleTilt * dist,
        controls.target.y + side * heading.y * poleTilt * dist,
        controls.target.z + Math.sign(offset.z || 1) * dist * Math.sqrt(1 - poleTilt * poleTilt),
      )
    }
    camera.up.copy(WORLD_UP)
    camera.lookAt(controls.target)
    camera.updateMatrixWorld()
  }
  syncOrbitAxis(controls)
  return !levelled
}
