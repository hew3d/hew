/**
 * View settings — module-level singletons for the Settings ▸ View pane.
 *
 * Five small per-person preferences about how the viewport feels:
 *   - zoom wheel speed   (five stops, Slow to Fast; the middle is today's speed)
 *   - coast after a drag (`smoothCamera`: orbit and pan inertia, default off)
 *   - animate view changes (`animateViewChanges`: the view die, Home, Scenes
 *                        and zoom moves animate, default on)
 *   - trackpad navigation (`trackpadNavigation`: two-finger scroll orbits and
 *                        Shift plus scroll pans, default off)
 *   - show tool hints    (the text that follows the pointer, default on)
 *   - show tool pointer  (the tool-shaped cursor icon, default on)
 *   - Measurements box position (top right or bottom right, default bottom right)
 *
 * Every default is today's behavior, so nothing changes until someone picks.
 *
 * Persistence + cross-window sync mirrors settings/theme.ts exactly, once per
 * setting (a small factory below keeps the five copies identical):
 *   - Persisted to localStorage under `hew.settings.<name>`.
 *   - Under Tauri, separate webview windows (main + Settings) do NOT share a
 *     `storage` event, so changes are ALSO broadcast via the same
 *     'settings-changed' Tauri global event the other settings use, each with
 *     its own payload key so every listener coexists on one channel.
 *   - The browser 'storage' event covers same-origin web tabs.
 */

import { msg } from '@lingui/core/macro'
import type { MessageDescriptor } from '@lingui/core'
import { isTauri } from '../io/fileHost'
import { sessionRenderProfile } from '../viewport/gpuCapability'
import type { DecimalMarkSetting } from './decimalMark'

export interface ViewSetting<T> {
  get(): T
  set(next: T): void
  subscribe(cb: (value: T) => void): () => void
}

export function makeSetting<T>(
  storageKey: string,
  payloadKey: string,
  fallback: T,
  parse: (raw: unknown) => T | undefined,
  serialize: (value: T) => string,
): ViewSetting<T> {
  function loadInitial(): T {
    try {
      const parsed = parse(localStorage.getItem(storageKey))
      if (parsed !== undefined) return parsed
    } catch {
      /* ignore — privacy mode / unavailable storage */
    }
    return fallback
  }

  let current: T = loadInitial()
  const subscribers = new Set<(value: T) => void>()
  let tauriEmit: ((event: string, payload?: unknown) => Promise<void>) | null = null

  function notify(): void {
    for (const cb of subscribers) cb(current)
  }

  function broadcastTauri(value: T): void {
    if (!isTauri) return
    if (tauriEmit !== null) {
      tauriEmit('settings-changed', { [payloadKey]: value }).catch(() => { /* ignore */ })
      return
    }
    import('@tauri-apps/api/event').then(({ emit }) => {
      tauriEmit = emit
      return emit('settings-changed', { [payloadKey]: value })
    }).catch(() => { /* ignore */ })
  }

  function applyExternal(next: T | undefined): void {
    if (next === undefined || next === current) return
    current = next
    notify()
  }

  if (typeof window !== 'undefined') {
    window.addEventListener('storage', (ev) => {
      if (ev.key !== storageKey) return
      applyExternal(parse(ev.newValue))
    })

    if (isTauri) {
      import('@tauri-apps/api/event').then(({ listen }) => {
        return listen<Record<string, unknown>>('settings-changed', (event) => {
          const payload = event.payload
          if (payload === null || typeof payload !== 'object' || !(payloadKey in payload)) return
          applyExternal(parse(payload[payloadKey]))
        })
      }).catch(() => { /* ignore */ })
    }
  }

  return {
    get: () => current,
    set(next: T): void {
      current = next
      try {
        localStorage.setItem(storageKey, serialize(next))
      } catch {
        /* ignore quota / privacy-mode errors */
      }
      notify()
      broadcastTauri(next)
    },
    subscribe(cb: (value: T) => void): () => void {
      subscribers.add(cb)
      return () => subscribers.delete(cb)
    },
  }
}

/** Parses a persisted/broadcast boolean given as 'true'/'false' or a real boolean. */
export function parseBool(raw: unknown): boolean | undefined {
  if (raw === true || raw === 'true') return true
  if (raw === false || raw === 'false') return false
  return undefined
}

// ---------------------------------------------------------------------------
// Zoom wheel speed
// ---------------------------------------------------------------------------

/** Multipliers on the wheel dolly step, Slow to Fast. The middle (1) is today's speed. */
export const ZOOM_WHEEL_FACTORS = [0.5, 0.71, 1, 1.41, 2] as const
/** Index of the default (today's speed) stop. */
export const DEFAULT_ZOOM_WHEEL_STOP = 2
export const ZOOM_WHEEL_LABELS: readonly MessageDescriptor[] = [msg`Slow`, msg`Slower`, msg`Normal`, msg`Faster`, msg`Fast`]

function parseStop(raw: unknown): number | undefined {
  if (raw === null || raw === undefined || raw === '') return undefined
  const n = typeof raw === 'number' ? raw : Number(raw)
  return Number.isInteger(n) && n >= 0 && n < ZOOM_WHEEL_FACTORS.length ? n : undefined
}

const zoomWheelStop = makeSetting<number>(
  'hew.settings.zoomWheelSpeed', 'zoomWheelSpeed', DEFAULT_ZOOM_WHEEL_STOP, parseStop, String,
)
/** The chosen wheel-speed stop, 0 (Slow) to 4 (Fast). */
export const getZoomWheelStop = zoomWheelStop.get
export const setZoomWheelStop = zoomWheelStop.set
export const subscribeZoomWheelStop = zoomWheelStop.subscribe

/** The multiplier for a stop (out-of-range stops clamp to the default). */
export function zoomWheelFactor(stop: number): number {
  return ZOOM_WHEEL_FACTORS[stop] ?? ZOOM_WHEEL_FACTORS[DEFAULT_ZOOM_WHEEL_STOP]
}

/**
 * The value for OrbitControls' `zoomSpeed` (its default, 1, is today's
 * speed): the wheel dolly step is scaled by this.
 */
export function getZoomWheelSpeed(): number {
  return zoomWheelFactor(zoomWheelStop.get())
}

// ---------------------------------------------------------------------------
// Coast after a drag (the `smoothCamera` key) and animate view changes
// ---------------------------------------------------------------------------

/**
 * Orbit and pan inertia: the coast after a drag, and damping. Off by
 * default. Stored under the key it has always had; it no longer drives
 * view animation (see Animate view changes below).
 */
const smoothCamera = makeSetting<boolean>(
  'hew.settings.smoothCamera', 'smoothCamera', false, parseBool, String,
)
export const getSmoothCamera = smoothCamera.get
export const setSmoothCamera = smoothCamera.set
export const subscribeSmoothCamera = smoothCamera.subscribe

// ---------------------------------------------------------------------------
// Decimal mark (Automatic, Period or Comma). The readers live in
// settings/decimalMark.ts, which re-exports these.
// ---------------------------------------------------------------------------

function parseDecimalMark(raw: unknown): DecimalMarkSetting | undefined {
  return raw === 'auto' || raw === 'period' || raw === 'comma' ? raw : undefined
}

const decimalMark = makeSetting<DecimalMarkSetting>(
  'hew.settings.decimalMark', 'decimalMark', 'auto', parseDecimalMark, String,
)
export const getDecimalMarkSetting = decimalMark.get
export const setDecimalMarkSetting = decimalMark.set
export const subscribeDecimalMarkSetting = decimalMark.subscribe

const ANIMATE_VIEW_CHANGES_KEY = 'hew.settings.animateViewChanges'
const SMOOTH_CAMERA_KEY = 'hew.settings.smoothCamera'

/**
 * One-time step, run at module load before Animate view changes is made: if
 * its key has never been stored, write it from the stored Smooth camera value
 * (so a person who turned animations off keeps them off), or true when
 * neither is stored. Garbage counts as not stored. After this the two keys
 * are independent.
 */
function seedAnimateViewChanges(): void {
  try {
    if (parseBool(localStorage.getItem(ANIMATE_VIEW_CHANGES_KEY)) !== undefined) return
    const smooth = parseBool(localStorage.getItem(SMOOTH_CAMERA_KEY))
    localStorage.setItem(ANIMATE_VIEW_CHANGES_KEY, String(smooth ?? true))
  } catch {
    /* ignore — privacy mode / unavailable storage */
  }
}
seedAnimateViewChanges()

/** Animate the view die, Home, Scenes and zoom moves. On by default. */
const animateViewChanges = makeSetting<boolean>(
  ANIMATE_VIEW_CHANGES_KEY, 'animateViewChanges', true, parseBool, String,
)
export const getAnimateViewChanges = animateViewChanges.get
export const setAnimateViewChanges = animateViewChanges.set
export const subscribeAnimateViewChanges = animateViewChanges.subscribe

/** Two-finger scroll orbits and Shift plus scroll pans. Off by default. */
const trackpadNavigation = makeSetting<boolean>(
  'hew.settings.trackpadNavigation', 'trackpadNavigation', false, parseBool, String,
)
export const getTrackpadNavigation = trackpadNavigation.get
export const setTrackpadNavigation = trackpadNavigation.set
export const subscribeTrackpadNavigation = trackpadNavigation.subscribe

/** Use right-drag for pan instead of hold-to-fly (Fly stays in the Camera menu
 * and the palette). Off by default. */
const rightButtonPan = makeSetting<boolean>(
  'hew.settings.rightButtonPan', 'rightButtonPan', false, parseBool, String,
)
export const getRightButtonPan = rightButtonPan.get
export const setRightButtonPan = rightButtonPan.set
export const subscribeRightButtonPan = rightButtonPan.subscribe

/**
 * Whether a camera move should animate. Off when the requested duration is
 * zero, the OS asks for reduced motion, or Animate view changes is off
 * (which wins over the Scene Transitions menu check). The caller passes
 * getAnimateViewChanges(); coasting does not come through here.
 */
export function shouldAnimateCamera(durationMs: number, reducedMotion: boolean, animate: boolean): boolean {
  return durationMs > 0 && !reducedMotion && animate
}

/** Whether orbit/pan inertia (the coasting tail after a drag) is on. */
export function inertiaEnabled(preciseOrbitHeld: boolean, smooth: boolean): boolean {
  return smooth && !preciseOrbitHeld
}

// ---------------------------------------------------------------------------
// Cursor hints
// ---------------------------------------------------------------------------

const showToolHints = makeSetting<boolean>(
  'hew.settings.showToolHints', 'showToolHints', true, parseBool, String,
)
export const getShowToolHints = showToolHints.get
export const setShowToolHints = showToolHints.set
export const subscribeShowToolHints = showToolHints.subscribe

const showToolPointer = makeSetting<boolean>(
  'hew.settings.showToolPointer', 'showToolPointer', true, parseBool, String,
)
export const getShowToolPointer = showToolPointer.get
export const setShowToolPointer = showToolPointer.set
export const subscribeShowToolPointer = showToolPointer.subscribe

/** The CSS cursor used when the tool-shaped pointer is switched off. */
export const PLAIN_CURSOR = 'default'

/** The canvas cursor: the tool-shaped one, or the plain arrow when that is off. */
export function resolveToolCursor(showPointer: boolean, toolCursor: () => string): string {
  return showPointer ? toolCursor() : PLAIN_CURSOR
}

/** Cursor overrides that outrank the tool cursor while they last. */
export interface TransientCursorState {
  shiftPan: boolean
  shiftFov: boolean
  fovDrag: boolean
  eyedropper: boolean
}

/**
 * Whether flipping the pointer setting may repaint the tool cursor right now.
 * Not while a transient cursor (Shift-pan, Shift-fov, a fov drag, the paint
 * eyedropper) is live: that gesture's own writer restores through the same
 * setting-aware pipeline when it ends.
 */
export function mayReapplyToolCursor(t: TransientCursorState): boolean {
  return !(t.shiftPan || t.shiftFov || t.fovDrag || t.eyedropper)
}

// ---------------------------------------------------------------------------
// Measurements box position
// ---------------------------------------------------------------------------

export type MeasurementsPosition = 'top-right' | 'bottom-right'

function parsePosition(raw: unknown): MeasurementsPosition | undefined {
  return raw === 'top-right' || raw === 'bottom-right' ? raw : undefined
}

const measurementsPosition = makeSetting<MeasurementsPosition>(
  'hew.settings.measurementsPosition', 'measurementsPosition', 'bottom-right', parsePosition, (v) => v,
)
export const getMeasurementsPosition = measurementsPosition.get
export const setMeasurementsPosition = measurementsPosition.set
export const subscribeMeasurementsPosition = measurementsPosition.subscribe

// ---------------------------------------------------------------------------
// Part axes
// ---------------------------------------------------------------------------

/** View ▸ Part Axes: draw the frame of the selected or edited component. */
const showPartAxes = makeSetting<boolean>(
  'hew.settings.showPartAxes', 'showPartAxes', false, parseBool, String,
)
export const getShowPartAxes = showPartAxes.get
export const setShowPartAxes = showPartAxes.set
export const subscribeShowPartAxes = showPartAxes.subscribe

// ---------------------------------------------------------------------------
// Hide Rest of Model
// ---------------------------------------------------------------------------

/** View ▸ Hide Rest of Model: while a context is open, hide everything outside it. */
const hideRestOfModel = makeSetting<boolean>(
  'hew.settings.hideRestOfModel', 'hideRestOfModel', false, parseBool, String,
)
export const getHideRestOfModel = hideRestOfModel.get
export const setHideRestOfModel = hideRestOfModel.set
export const subscribeHideRestOfModel = hideRestOfModel.subscribe

// ---------------------------------------------------------------------------
// Realistic materials
// ---------------------------------------------------------------------------

/** View ▸ Realistic Materials. `null` is "never chosen", which follows the GPU. */
const realisticMaterials = makeSetting<boolean | null>(
  'hew.settings.realisticMaterials', 'realisticMaterials', null, parseBool, String,
)
/** The stored choice, or `null`; what draws is `currentRealisticMaterials`. */
export const getRealisticMaterials = realisticMaterials.get
export const setRealisticMaterials: (on: boolean) => void = realisticMaterials.set
export const subscribeRealisticMaterials = realisticMaterials.subscribe

/** A stored choice wins; with none, on for a hardware GPU and off for a
 *  software rasterizer or no WebGL at all. */
export function resolveRealisticMaterials(stored: boolean | null, software: boolean): boolean {
  return stored ?? !software
}

/** Whether this window draws realistic materials right now. */
export function currentRealisticMaterials(): boolean {
  return resolveRealisticMaterials(realisticMaterials.get(), sessionRenderProfile().software)
}

// ---------------------------------------------------------------------------
// Outliner sort
// ---------------------------------------------------------------------------

/** How the Outliner orders the rows at each level. */
export type OutlinerSort = 'document' | 'name' | 'kind'

export const OUTLINER_SORT_LABELS: Record<OutlinerSort, MessageDescriptor> = {
  document: msg`Document order`,
  name: msg`Name`,
  kind: msg`Kind`,
}

function parseOutlinerSort(raw: unknown): OutlinerSort | undefined {
  return raw === 'document' || raw === 'name' || raw === 'kind' ? raw : undefined
}

const outlinerSort = makeSetting<OutlinerSort>(
  'hew.settings.outlinerSort', 'outlinerSort', 'document', parseOutlinerSort, (v) => v,
)
export const getOutlinerSort = outlinerSort.get
export const setOutlinerSort = outlinerSort.set
export const subscribeOutlinerSort = outlinerSort.subscribe
