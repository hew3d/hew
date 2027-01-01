import * as THREE from 'three'
import type { OrbitControls } from 'three/examples/jsm/controls/OrbitControls.js'
import { pendingPolar, setPendingPolar } from './orbitDragSwitch'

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
 *   back on world +Z or -Z, whichever is nearer. A view that looks straight
 *   down or up keeps a stored `up` only because it fixes the view's heading;
 *   leaving the pole turns that heading into a tiny, equivalent tilt of the
 *   eye.
 *
 * The update wrapper also carries an orbit over the poles. The polar limits
 * keep the eye a margin away from them (at a pole the view basis is
 * degenerate), so a rotation that would enter the margin instead moves the
 * eye to the mirror pose on the far side and negates `up`: the view goes on
 * turning and ends up inverted.
 */

interface ControlsInternals {
  _quat: THREE.Quaternion
  _quatInverse: THREE.Quaternion
}

const WORLD_Y = new THREE.Vector3(0, 1, 0)

/** An `up` whose z is closer to zero than this counts as +Z. */
const UP_Z_TOLERANCE = 1e-6

/** Which way up a camera with this `up.z` is: 1 upright, -1 inverted. */
function upSign(z: number): 1 | -1 {
  return z < -UP_Z_TOLERANCE ? -1 : 1
}

/**
 * Which way up a camera with this `up` looks on screen from along `view`
 * (eye to target): the sign of the z of `up` squared to the view. Looking
 * straight up or down, or with a degenerate `up`, that z says nothing and
 * the sign of `up.z` decides. A horizontal `up` counts as upright.
 */
function screenUpSign(up: THREE.Vector3, view: THREE.Vector3): 1 | -1 {
  if (Math.abs(up.z) <= UP_Z_TOLERANCE) return 1
  const forward = view.clone().normalize()
  const screen = up.clone().normalize()
  screen.addScaledVector(forward, -screen.dot(forward))
  return upSign(Math.abs(screen.z) > UP_Z_TOLERANCE ? screen.z : up.z)
}

/**
 * Whether a camera with this `up`, looking along `view` (eye to target), sees
 * the scene upside down. A straight-down or straight-up view whose `up` lies
 * in the XY plane is upright: its heading is kept, so it is not inverted.
 */
export function isInverted(up: [number, number, number], view: [number, number, number]): boolean {
  return screenUpSign(new THREE.Vector3(...up), new THREE.Vector3(...view)) < 0
}

/** Point the controls' turning axis at the camera's present `up`. */
export function syncOrbitAxis(controls: OrbitControls): void {
  const internals = controls as unknown as ControlsInternals
  if (internals._quat === undefined || internals._quatInverse === undefined) return
  internals._quat.setFromUnitVectors(controls.object.up, WORLD_Y)
  internals._quatInverse.copy(internals._quat).invert()
}

/**
 * If the pending rotation would carry the eye into a polar margin, move the
 * eye to the mirror pose on the far side of that pole (same distance, angle
 * mirrored, opposite heading) and negate `camera.up`. Returns the polar
 * rotation that was pending, or null when nothing was crossed.
 */
function crossPole(controls: OrbitControls): number | null {
  const pending = pendingPolar(controls)
  if (pending === null || pending === 0) return null
  const step = controls.enableDamping ? pending * controls.dampingFactor : pending
  const camera = controls.object
  const axis = camera.up.clone().normalize()
  const offset = camera.position.clone().sub(controls.target)
  const radius = offset.length()
  const along = offset.dot(axis)
  const horizontal = offset.addScaledVector(axis, -along)
  const across = horizontal.length()
  const polar = Math.atan2(across, along) + step
  const { minPolarAngle: min, maxPolarAngle: max } = controls
  const overTop = step < 0 && polar < min
  const overBottom = step > 0 && polar > max
  // An eye exactly on the axis has no heading to keep.
  if (!(overTop || overBottom) || !(across > radius * 1e-12)) return null
  const mirrored = overTop
    ? Math.min(max, Math.max(-polar, min))
    : Math.max(min, Math.min(2 * Math.PI - polar, max))
  camera.position
    .copy(controls.target)
    .addScaledVector(axis, radius * Math.cos(mirrored))
    .addScaledVector(horizontal, (-radius * Math.sin(mirrored)) / across)
  camera.up.negate()
  return pending
}

/**
 * Make `controls.update()` refresh the turning axis first, and cross a pole
 * the pending rotation would run into, for the life of this instance.
 * Idempotent.
 */
export function followCameraUp(controls: OrbitControls): void {
  const marked = controls as OrbitControls & { __followsCameraUp?: boolean }
  if (marked.__followsCameraUp === true) return
  marked.__followsCameraUp = true
  const update = controls.update.bind(controls)
  controls.update = (deltaTime?: number | null): boolean => {
    const crossed = crossPole(controls)
    syncOrbitAxis(controls)
    if (crossed === null) return update(deltaTime)
    // The eye is already where this step takes it; the rest of the rotation
    // carries on with the same sign, measured from the new `up`.
    setPendingPolar(controls, 0)
    const changed = update(deltaTime)
    setPendingPolar(controls, controls.enableDamping ? crossed * (1 - controls.dampingFactor) : 0)
    return changed
  }
}

/**
 * Put the camera's `up` on world +Z, or -Z for an inverted view, without
 * changing what it looks at. An oblique view stored with some other `up` is
 * rolled level: Hew's cameras never roll, and turning about that other axis
 * was the defect.
 * `poleTilt` is the horizontal-to-vertical ratio of the eye offset below
 * which a view counts as straight down or up; such a view's heading comes
 * from `up`, so it is carried over as a `poleTilt` tilt of the eye (the
 * same pose the Top and Bottom standard views bake in). Returns whether
 * anything changed.
 */
export function levelOrbitAxis(controls: OrbitControls, poleTilt: number): boolean {
  const camera = controls.object
  const up = camera.up
  const sign = screenUpSign(up, controls.target.clone().sub(camera.position))
  const levelled = up.x === 0 && up.y === 0 && up.z === sign
  if (!levelled) {
    const offset = camera.position.clone().sub(controls.target)
    const dist = offset.length()
    const horizontal = Math.hypot(offset.x, offset.y)
    const heading = new THREE.Vector2(up.x, up.y)
    if (dist > 0 && horizontal / dist < 0.0316 && heading.lengthSq() > 1e-12) {
      // Straight down: the screen's top points along `up`, so the eye sits
      // on the opposite side. Straight up, or inverted, it is the other way
      // round.
      heading.normalize()
      const side = (offset.z >= 0 ? -1 : 1) * sign
      camera.position.set(
        controls.target.x + side * heading.x * poleTilt * dist,
        controls.target.y + side * heading.y * poleTilt * dist,
        controls.target.z + Math.sign(offset.z || 1) * dist * Math.sqrt(1 - poleTilt * poleTilt),
      )
    }
    camera.up.set(0, 0, sign)
    camera.lookAt(controls.target)
    camera.updateMatrixWorld()
  }
  syncOrbitAxis(controls)
  return !levelled
}

/**
 * The `up` a pose should leave on the camera. A stored camera's `up` is its
 * pitched screen-up (perpendicular to the view direction); left on
 * `camera.up` it becomes OrbitControls' turning axis, so orbiting from a
 * scene's view rolled the horizon instead of turning about the vertical. A
 * view that is not straight up or down is the same orientation with the
 * world's up or its inverse (Hew's cameras do not roll), so that is what
 * stays; a straight-down view keeps the stored one, which is all that fixes
 * its heading.
 */
export function levelledUp(
  eye: [number, number, number],
  target: [number, number, number],
  up: [number, number, number],
): [number, number, number] {
  const dx = target[0] - eye[0]
  const dy = target[1] - eye[1]
  const dz = target[2] - eye[2]
  const len = Math.hypot(dx, dy, dz)
  if (len === 0 || Math.abs(dz) / len > 0.9995) return up
  return [0, 0, screenUpSign(new THREE.Vector3(...up), new THREE.Vector3(dx, dy, dz))]
}
