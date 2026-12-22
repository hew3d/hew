/**
 * Whether a plugin command holds this window's document
 * (docs/agents/PLUGINS.md "Compounds"): the one piece of state the live
 * bridge, the test harness, and the busy notice share. While it is set the
 * kernel refuses every UI edit (`DocumentBusy`), the input layer ignores
 * gestures, and `BusyNotice` offers Cancel.
 *
 * A tiny external store rather than React state: the bridge and the
 * harness are not components, and `useBusy` reads it through
 * `useSyncExternalStore`.
 */

import { useSyncExternalStore } from 'react'

export interface BusyState {
  /** The plugin's id. Never shown to a person. */
  plugin: string
  /** The plugin's display name, or null when there is none to show. */
  pluginName: string | null
  /** The command's own label, when it declares one. */
  label: string | null
  /** `performance.now()` when the command started. */
  startedAt: number
  /** Aborts the command: the document goes back to how it was. */
  cancel(): void
}

let current: BusyState | null = null
const listeners = new Set<() => void>()

/** Sets (or, with `null`, clears) the busy state and tells every
 * subscriber. */
export function setBusy(next: BusyState | null): void {
  // Said even when nothing changes: `null` is "the document is free", which
  // ends a notice `announceBusy` put up.
  setAnnounced(false)
  if (next === current) return
  current = next
  for (const listener of [...listeners]) listener()
}

/** Tells every subscriber the document may have become free or held, with no
 * change to the store itself: a pending open or import holds the document
 * too (`LiveBridgeDeps.isOpeningDocument`), and what waits for it listens
 * here. */
export function notifyBusy(): void {
  for (const listener of [...listeners]) listener()
}

/** The current busy state, or `null` when the document is free. */
export function getBusy(): BusyState | null {
  return current
}

let openHeld = false

/** A pending open or import holds the document (`App`'s `holdOpen`). The
 * plugin store above is not set by it, so a write path that reads the store
 * alone would miss it: those paths ask `isDocumentHeld` instead. */
export function setOpenHold(held: boolean): void {
  openHeld = held
}

/** Whether a plugin command or a pending open or import holds the document:
 * what a control that writes through the API checks before it runs. */
export function isDocumentHeld(): boolean {
  return current !== null || openHeld
}

/** Calls `listener` after every change; returns the unsubscribe. */
export function subscribeBusy(listener: () => void): () => void {
  listeners.add(listener)
  return () => {
    listeners.delete(listener)
  }
}

let pulses = 0
const pulseListeners = new Set<() => void>()

/** Answers an attempt that was blocked: the busy notice, if one is up,
 * plays its emphasis once. */
export function pulseBusy(): void {
  pulses++
  for (const listener of [...pulseListeners]) listener()
}

/** How many pulses there have been; it only goes up. */
export function getBusyPulse(): number {
  return pulses
}

/** Calls `listener` after every pulse; returns the unsubscribe. */
export function subscribeBusyPulse(listener: () => void): () => void {
  pulseListeners.add(listener)
  return () => {
    pulseListeners.delete(listener)
  }
}

let announced = false
let announcedTimer: ReturnType<typeof setTimeout> | null = null
const announceListeners = new Set<() => void>()

/** How long `announceBusy` keeps a notice of its own up. */
export const ANNOUNCED_BUSY_MS = 3_000

function setAnnounced(next: boolean): void {
  if (announcedTimer !== null) clearTimeout(announcedTimer)
  announcedTimer = next ? setTimeout(() => setAnnounced(false), ANNOUNCED_BUSY_MS) : null
  if (next === announced) return
  announced = next
  for (const listener of [...announceListeners]) listener()
}

/** `pulseBusy()` for a caller that knows the document is held but cannot
 *  tell that anything is on screen to pulse (a hold this store knows nothing
 *  of): with no busy state, the notice goes up by itself for a moment, or
 *  until a command of this window takes the document. */
export function announceBusy(): void {
  pulseBusy()
  if (current === null) setAnnounced(true)
}

/** Takes down a notice `announceBusy` put up: the window that showed it is
 *  going. */
export function dismissAnnouncedBusy(): void {
  setAnnounced(false)
}

/** Whether a notice `announceBusy` put up by itself is showing. */
export function getAnnouncedBusy(): boolean {
  return announced
}

export function subscribeAnnouncedBusy(listener: () => void): () => void {
  announceListeners.add(listener)
  return () => {
    announceListeners.delete(listener)
  }
}

/** The busy state, re-rendering on every change. */
export function useBusy(): BusyState | null {
  return useSyncExternalStore(subscribeBusy, getBusy, getBusy)
}
