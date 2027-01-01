/**
 * 3D mouse settings — module-level singleton for the Settings ▸ 3D Mouse
 * page, read by the viewport on every frame of 3D mouse navigation.
 *
 * The model always follows the cap (the 3Dconnexion driver's Object mode,
 * see viewport/sixAxisNavigation.ts). The horizon can be locked, the
 * pivot and the crosshair at the middle of the view can be hidden, and each
 * of the device's six axes can be turned off, reversed, and given its own
 * sensitivity. The axes are the device's own, in the order it reports them
 * (see viewport/sixAxisNavigation.ts): left/right, forward/back,
 * up/down, then tilt, roll, and spin about those three.
 *
 * Sensitivity is a gain on the device's numbers: 1 leaves them as they
 * are, 2 doubles them. It moves in steps of 0.1 (`snapSensitivity`), from
 * `MIN_SENSITIVITY` to `MAX_SENSITIVITY`.
 *
 * Persistence and cross-window sync come from the shared factory in
 * `view.ts`: localStorage under `hew.settings.spaceMouse` (as JSON), the
 * Tauri 'settings-changed' event under the payload key `spaceMouse`, and the
 * browser 'storage' event for web tabs.
 */

import { isTauri } from '../io/fileHost'
import { isMac } from '../platform'
import { msg } from '@lingui/core/macro'
import type { MessageDescriptor } from '@lingui/core'
import { makeSetting } from './view'
import type { SixAxisMotion, V3 } from '../input/navigationDevice'

/** Whether this build of Hew can read a 3D mouse: the desktop shell does, on
 * Linux and Windows (shells/tauri/src-tauri/src/spacemouse.rs). Elsewhere
 * the settings are not shown. */
export function canReadSpaceMouse(): boolean {
  return isTauri && !isMac
}

export interface SpaceMouseAxis {
  enabled: boolean
  reversed: boolean
  /** Gain on the device's numbers: 1 leaves them as they are. */
  sensitivity: number
}

export interface SpaceMouseSettings {
  /** The horizon kept level: Z up, the roll ignored, the tilt stopping
   * short of the poles. */
  lockHorizon: boolean
  /** The pivot the view turns about shown while the view moves. */
  showPivot: boolean
  /** A crosshair at the middle of the view, where the ray that finds the
   * pivot starts. */
  showCrosshair: boolean
  /** Always six: left/right, forward/back, up/down, tilt, roll, spin. */
  axes: readonly SpaceMouseAxis[]
}

/** The six axes' names, in the device's order. */
export const AXIS_LABELS: readonly MessageDescriptor[] = [
  msg`Left / right`,
  msg`Forward / back`,
  msg`Up / down`,
  msg`Tilt`,
  msg`Roll`,
  msg`Spin`,
]

/** The sensitivity's range. */
export const MIN_SENSITIVITY = 0.1
export const MAX_SENSITIVITY = 4

/** A sensitivity on the 0.1 grid, within range. */
export function snapSensitivity(v: number): number {
  return Math.max(MIN_SENSITIVITY, Math.min(MAX_SENSITIVITY, Math.round(v * 10) / 10))
}

export const DEFAULT_AXIS: SpaceMouseAxis = { enabled: true, reversed: false, sensitivity: 1 }

export const DEFAULT_SPACE_MOUSE_SETTINGS: SpaceMouseSettings = {
  lockHorizon: true,
  showPivot: true,
  showCrosshair: true,
  axes: [DEFAULT_AXIS, DEFAULT_AXIS, DEFAULT_AXIS, DEFAULT_AXIS, DEFAULT_AXIS, DEFAULT_AXIS],
}

function parseAxis(raw: unknown): SpaceMouseAxis {
  if (typeof raw !== 'object' || raw === null) return DEFAULT_AXIS
  const o = raw as Record<string, unknown>
  const s = o.sensitivity
  return {
    enabled: typeof o.enabled === 'boolean' ? o.enabled : DEFAULT_AXIS.enabled,
    reversed: typeof o.reversed === 'boolean' ? o.reversed : DEFAULT_AXIS.reversed,
    sensitivity:
      typeof s === 'number' && Number.isFinite(s) ? snapSensitivity(s) : DEFAULT_AXIS.sensitivity,
  }
}

/** Parses a persisted (JSON text) or broadcast (object) value; a missing or
 * malformed field takes its default. */
export function parseSpaceMouseSettings(raw: unknown): SpaceMouseSettings | undefined {
  let obj: unknown = raw
  if (typeof raw === 'string') {
    try {
      obj = JSON.parse(raw)
    } catch {
      return undefined
    }
  }
  if (typeof obj !== 'object' || obj === null) return undefined
  const o = obj as Record<string, unknown>
  const axes = Array.isArray(o.axes) ? o.axes : []
  return {
    lockHorizon: typeof o.lockHorizon === 'boolean' ? o.lockHorizon : DEFAULT_SPACE_MOUSE_SETTINGS.lockHorizon,
    showPivot: typeof o.showPivot === 'boolean' ? o.showPivot : DEFAULT_SPACE_MOUSE_SETTINGS.showPivot,
    showCrosshair: typeof o.showCrosshair === 'boolean' ? o.showCrosshair : DEFAULT_SPACE_MOUSE_SETTINGS.showCrosshair,
    axes: Array.from({ length: 6 }, (_, i) => parseAxis(axes[i])),
  }
}

const spaceMouse = makeSetting<SpaceMouseSettings>(
  'hew.settings.spaceMouse',
  'spaceMouse',
  DEFAULT_SPACE_MOUSE_SETTINGS,
  parseSpaceMouseSettings,
  (v) => JSON.stringify(v),
)
export const getSpaceMouseSettings = spaceMouse.get
export const setSpaceMouseSettings = spaceMouse.set
export const subscribeSpaceMouseSettings = spaceMouse.subscribe

/** Whether every setting is at its default. */
export function isDefaultSpaceMouseSettings(s: SpaceMouseSettings): boolean {
  const d = DEFAULT_SPACE_MOUSE_SETTINGS
  return (
    s.lockHorizon === d.lockHorizon &&
    s.showPivot === d.showPivot &&
    s.showCrosshair === d.showCrosshair &&
    s.axes.every((a, i) => a.enabled === d.axes[i].enabled && a.reversed === d.axes[i].reversed && a.sensitivity === d.axes[i].sensitivity)
  )
}

/** A motion report as the settings shape it: axes turned off read zero, reversed axes change sign, and each axis is scaled by its
 * sensitivity. */
export function shapeMotion(m: SixAxisMotion, s: SpaceMouseSettings): SixAxisMotion {
  const one = (v: number, i: number): number => {
    const a = s.axes[i]
    if (!a.enabled || v === 0) return 0
    return (a.reversed ? -v : v) * a.sensitivity
  }
  const t: V3 = [one(m.t[0], 0), one(m.t[1], 1), one(m.t[2], 2)]
  const r: V3 = [one(m.r[0], 3), one(m.r[1], 4), one(m.r[2], 5)]
  return { t, r }
}
