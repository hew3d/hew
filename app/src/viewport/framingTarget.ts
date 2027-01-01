import * as THREE from 'three'

/**
 * Where to aim so that `center` shows `shiftWorld` (world units at its depth)
 * left of the canvas center: `center` moved that far along screen-right.
 * `eyeDir` is the unit direction from the target to the eye. Screen-right
 * comes from the camera's own `up`, so an inverted view shifts the right way.
 */
export function insetFramingTarget(
  center: THREE.Vector3,
  eyeDir: THREE.Vector3,
  camera: { up: THREE.Vector3; quaternion: THREE.Quaternion },
  shiftWorld: number,
): THREE.Vector3 {
  const right = eyeDir.clone().negate().cross(camera.up)
  // Looking along `up` leaves the cross product without a direction.
  if (right.lengthSq() < 1e-12) right.set(1, 0, 0).applyQuaternion(camera.quaternion)
  return center.clone().addScaledVector(right.normalize(), shiftWorld)
}
