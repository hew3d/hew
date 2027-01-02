/**
 * sixAxisNavigation — the pure integrator behind six-axis navigation: a 3D
 * mouse (a 3Dconnexion SpaceMouse or a compatible device), or any device
 * that reports through `input/navigationDevice.ts`. No three.js or DOM
 * imports, so it tests in Node like `flyNavigation.ts`.
 *
 * The device reports a deflection, not a displacement: how far the cap is
 * pushed sets a SPEED, and the integrator turns speed into motion per frame
 * by wall-clock delta time. A cap at rest reports zeros and the view stops.
 *
 * The model follows the cap (the 3Dconnexion driver's Object mode, the only
 * one: Target Camera and Fly were tried and dropped). Push the cap right and
 * the model moves right; twist it clockwise and the model turns clockwise.
 * The camera does the opposite, about a pivot.
 *
 * Every device axis maps straight onto the matching screen axis, roll
 * included, and the view turns about the pivot: what FreeCAD does. One
 * option, "lock the horizon" (Hew is Z-up), keeps the horizon level
 * instead: a twist turns the view about the world Z axis through the pivot,
 * the roll is ignored, and a tilt stops short of straight down and straight
 * up, so the view never flips over the pole. A view already upside down
 * (an orbit with the mouse goes over the poles) stays upside down, and one
 * already nearer a pole than the stop (the Top and Bottom views) stays
 * where it is until the cap tilts it away. Pan and zoom are the same either
 * way.
 *
 * In a parallel view a zoom changes the height the view spans and leaves the
 * eye where it is, as the mouse wheel does.
 *
 * The device's numbers go straight in, as other programs take them: no
 * normalization, no clamping, no response curve. Speed is linear in the
 * deflection (`ROTATE_RATE`, `PAN_RATE`, `ZOOM_RATE`, per device unit) and
 * the same with the horizon locked or not.
 *
 * The pivot (`pose.pivot`) is a point fixed in the world that the pan does
 * not carry along, as the 3Dconnexion driver's: after a pan it sits off the
 * middle of the screen and the camera turns rigidly about it, its view
 * direction with it. The look-at point (`pose.target`, the middle of the
 * screen) turns along; pan and zoom move it and the eye, never the pivot.
 * Without a pivot the view turns about the look-at point.
 *
 * Device axes: `x` right, `y` toward the user, `z` up; each rotation follows
 * the right-hand rule about its axis (`input/navigationDevice.ts`).
 */

import type { SixAxisMotion, V3 } from '../input/navigationDevice'

/** The camera the integrator moves. `scale` is the view's height in world
 * meters at the look-at point (perspective: from the distance and the fov;
 * parallel: the frustum height), so a pan crosses the same share of the
 * screen per second at any zoom. */
export interface SixAxisPose {
  eye: V3
  /** The look-at point, in the middle of the screen. */
  target: V3
  scale: number
  /** The point the view turns about (see the module doc); the look-at
   * point when absent. */
  pivot?: V3
  /** A parallel view: a zoom leaves the eye's distance alone. */
  parallel?: boolean
}

/** The camera's current up and screen-right directions. */
export interface SixAxisCamera {
  up: V3
  right: V3
}

/** What a step did: the new eye and look-at point, the camera's up direction, and
 * the factor the view's size changes by (a parallel view applies it to its
 * frustum; a perspective one already has it in the eye's distance). */
export interface SixAxisStep {
  eye: V3
  target: V3
  up: V3
  zoomFactor: number
}

/* The three rates are set to match the 3Dconnexion driver's default
 * speed, compared side by side with the same device and input (Hew had
 * moved about twice as fast). */
/** Radians per second per device unit, for turning (spacenavd reports up
 * to about ±350 at its default sensitivity: 1.1 rad/s there). */
export const ROTATE_RATE = 1.1 / 350
/** View heights per second per device unit, for panning. */
export const PAN_RATE = 0.6 / 350
/** e-folds per second per device unit, for zooming: as fast, at the start,
 * as a pan at the default 45° fov (`PAN_RATE` view heights are
 * 0.6 × 2 tan 22.5° ≈ 0.5 look-at distances), so forward/back and the pan
 * keep one pace. */
export const ZOOM_RATE = 0.5 / 350
/** The closest the view direction comes to straight down or up. */
export const MIN_POLE_ANGLE_RAD = (2 * Math.PI) / 180
/** The nearest the eye comes to the look-at point, in meters. */
export const MIN_DISTANCE = 1e-3
/** A frame longer than this (a stall, a tab switch) moves as if it were
 * this long, so the view never jumps. */
export const MAX_FRAME_MS = 100

/** Whether a motion report is the cap at rest. */
export function isAtRest(m: SixAxisMotion): boolean {
  return m.t.every((v) => v === 0) && m.r.every((v) => v === 0)
}

function sub(a: V3, b: V3): V3 {
  return [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
function add(a: V3, b: V3): V3 {
  return [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
function scale(a: V3, s: number): V3 {
  return [a[0] * s, a[1] * s, a[2] * s]
}
function cross(a: V3, b: V3): V3 {
  return [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
function dot(a: V3, b: V3): number {
  return a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
function len(a: V3): number {
  return Math.hypot(a[0], a[1], a[2])
}
function norm(a: V3): V3 {
  const l = len(a)
  return l > 0 ? scale(a, 1 / l) : [0, 0, 0]
}

/** Rotates `v` about the unit axis `k` by `angle` (Rodrigues). */
export function rotateAbout(v: V3, k: V3, angle: number): V3 {
  const c = Math.cos(angle)
  const s = Math.sin(angle)
  const kv = cross(k, v)
  const kd = dot(k, v) * (1 - c)
  return [v[0] * c + kv[0] * s + k[0] * kd, v[1] * c + kv[1] * s + k[1] * kd, v[2] * c + kv[2] * s + k[2] * kd]
}

/**
 * One frame of navigation: the camera, the look-at point, and the camera's up
 * direction after `dtMs` of `motion`, with the horizon locked or free (see
 * the module doc).
 */
export function sixAxisStep(
  pose: SixAxisPose,
  motion: SixAxisMotion,
  dtMs: number,
  camera: SixAxisCamera,
  lockHorizon: boolean,
): SixAxisStep {
  return lockHorizon ? stepLevel(pose, motion, dtMs, camera) : stepFree(pose, motion, dtMs, camera.up)
}

/**
 * The horizon locked. The up direction is world +Z, or -Z for a view that is
 * upside down. The camera's own screen-right direction is used when the view
 * looks straight down or up and the right axis cannot be derived from the
 * view direction and Z.
 */
function stepLevel(
  pose: SixAxisPose,
  motion: SixAxisMotion,
  dtMs: number,
  camera: SixAxisCamera,
): SixAxisStep {
  const dt = Math.min(Math.max(dtMs, 0), MAX_FRAME_MS) / 1000
  const [x, y, z] = motion.t
  const [rx, , rz] = motion.r
  const up: V3 = [0, 0, camera.up[2] < 0 ? -1 : 1]

  let target = pose.target
  let offset = sub(pose.eye, target)
  let distance = len(offset)
  if (distance < MIN_DISTANCE) {
    offset = scale(norm(offset[0] === 0 && offset[1] === 0 && offset[2] === 0 ? [0, -1, 0] : offset), MIN_DISTANCE)
    distance = MIN_DISTANCE
  }
  const back = scale(offset, 1 / distance)
  let screenRight = norm(cross(scale(back, -1), up))
  if (len(screenRight) < 1e-9) screenRight = norm(camera.right)

  // Turn: the model follows the cap, so the camera turns the other way.
  // Twist about the vertical, then tilt about the screen's horizontal axis,
  // clamped short of the poles; both about the pivot, the eye and the
  // look-at point turning together.
  const yaw = -rz * ROTATE_RATE * dt
  offset = rotateAbout(offset, up, yaw)
  screenRight = rotateAbout(screenRight, up, yaw)
  const pitchNow = Math.acos(Math.max(-1, Math.min(1, dot(norm(offset), up))))
  const wanted = -rx * ROTATE_RATE * dt
  // A positive turn about screen-right lowers the eye (smaller angle to
  // `up` means the eye is above): rotating `offset` by +a about screenRight
  // moves it from above toward the front, increasing its polar angle. No
  // turn at all is always within the limits: a view already past one is not
  // pushed back.
  const minA = Math.min(0, MIN_POLE_ANGLE_RAD - pitchNow)
  const maxA = Math.max(0, Math.PI - MIN_POLE_ANGLE_RAD - pitchNow)
  const pitch = Math.max(minA, Math.min(maxA, wanted))
  offset = rotateAbout(offset, screenRight, pitch)
  if (pose.pivot !== undefined) {
    const turn = (v: V3): V3 => rotateAbout(rotateAbout(v, up, yaw), screenRight, pitch)
    target = add(pose.pivot, turn(sub(target, pose.pivot)))
  }

  // Zoom: the model comes toward the user when the cap is pulled toward
  // them, so the view closes in (y > 0 shrinks the distance).
  const zoomFactor = Math.exp(-y * ZOOM_RATE * dt)
  const newDistance = pose.parallel === true ? distance : Math.max(distance * zoomFactor, MIN_DISTANCE)
  offset = scale(norm(offset), newDistance)

  // Pan: the model moves with the cap across the screen; the camera and
  // the look-at point move the other way.
  const backNow = norm(offset)
  const screenUp = norm(cross(screenRight, scale(backNow, -1)))
  const step = PAN_RATE * pose.scale * dt
  const shift = add(scale(screenRight, -x * step), scale(screenUp, -z * step))
  target = add(target, shift)

  return { eye: add(target, offset), target, up, zoomFactor: pose.parallel === true ? zoomFactor : newDistance / distance }
}

/**
 * The horizon free: every device axis on the matching screen axis. The cap's
 * rotation becomes the model's rotation about the pivot in screen space
 * (tilt forward about screen-right, roll about the view direction, twist
 * about screen-up), so the camera turns the opposite way and its up
 * direction turns with it. `up` is the camera's current up direction.
 */
function stepFree(
  pose: SixAxisPose,
  motion: SixAxisMotion,
  dtMs: number,
  up: V3,
): SixAxisStep {
  const dt = Math.min(Math.max(dtMs, 0), MAX_FRAME_MS) / 1000
  const [x, y, z] = motion.t
  const [rx, ry, rz] = motion.r

  let target = pose.target
  let offset = sub(pose.eye, target)
  let distance = len(offset)
  if (distance < MIN_DISTANCE) {
    offset = scale(norm(offset[0] === 0 && offset[1] === 0 && offset[2] === 0 ? [0, -1, 0] : offset), MIN_DISTANCE)
    distance = MIN_DISTANCE
  }
  // The screen's axes: back toward the viewer, up, and right.
  const back = scale(offset, 1 / distance)
  let screenUp = norm(sub(up, scale(back, dot(up, back))))
  if (len(screenUp) < 1e-9) screenUp = norm(cross(back, [1, 0, 0]))
  const screenRight = cross(screenUp, back)

  // The model turns by the cap's rotation in screen space; the camera, its
  // view direction and its up turn the opposite way about the pivot.
  const omega = add(add(scale(screenRight, rx), scale(back, ry)), scale(screenUp, rz))
  const rate = len(omega)
  let newUp = screenUp
  if (rate > 0) {
    const axis = scale(omega, 1 / rate)
    const angle = -rate * ROTATE_RATE * dt
    offset = rotateAbout(offset, axis, angle)
    newUp = rotateAbout(screenUp, axis, angle)
    if (pose.pivot !== undefined) {
      target = add(pose.pivot, rotateAbout(sub(target, pose.pivot), axis, angle))
    }
  }

  const zoomFactor = Math.exp(-y * ZOOM_RATE * dt)
  const newDistance = pose.parallel === true ? distance : Math.max(distance * zoomFactor, MIN_DISTANCE)
  offset = scale(norm(offset), newDistance)

  const backNow = norm(offset)
  const rightNow = cross(newUp, backNow)
  const step = PAN_RATE * pose.scale * dt
  target = add(target, add(scale(rightNow, -x * step), scale(newUp, -z * step)))

  return { eye: add(target, offset), target, up: newUp, zoomFactor: pose.parallel === true ? zoomFactor : newDistance / distance }
}
