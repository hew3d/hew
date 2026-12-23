/**
 * Linked-copy notices — "Tell me when a change reaches linked copies"
 * (Settings ▸ Editing, default on) and how often each notice has been shown.
 *
 * One stored value, so the switch and the counts cannot disagree between
 * windows. Each kind of notice shows `LINKED_NOTICE_LIMIT` times and then
 * stays quiet; turning the switch back on starts the counts over.
 *
 * Persistence and cross-window sync come from the shared factory in
 * `view.ts`: localStorage under `hew.settings.linkedCopyNotices`, the Tauri
 * 'settings-changed' event under the payload key `linkedCopyNotices`, and
 * the browser 'storage' event for web tabs.
 */

import { makeSetting } from './view'

export type LinkedCopyNoticeKind = 'rename' | 'paint' | 'shape'

export interface LinkedCopyNotices {
  on: boolean
  rename: number
  paint: number
  shape: number
}

export const LINKED_NOTICE_LIMIT = 3

const DEFAULTS: LinkedCopyNotices = { on: true, rename: 0, paint: 0, shape: 0 }

const isCount = (n: unknown): n is number => typeof n === 'number' && Number.isInteger(n) && n >= 0

/** A stored (string) or broadcast (object) value, or undefined when unreadable. */
function parse(raw: unknown): LinkedCopyNotices | undefined {
  let value = raw
  if (typeof value === 'string') {
    try {
      value = JSON.parse(value)
    } catch {
      return undefined
    }
  }
  if (value === null || typeof value !== 'object') return undefined
  const { on, rename, paint, shape } = value as Record<string, unknown>
  if (typeof on !== 'boolean' || !isCount(rename) || !isCount(paint) || !isCount(shape)) return undefined
  return { on, rename, paint, shape }
}

const setting = makeSetting<LinkedCopyNotices>(
  'hew.settings.linkedCopyNotices', 'linkedCopyNotices', DEFAULTS, parse, JSON.stringify,
)

export const getLinkedCopyNotices = setting.get
export const subscribeLinkedCopyNotices = setting.subscribe

export function setLinkedCopyNoticesOn(on: boolean): void {
  const current = setting.get()
  setting.set(on && !current.on ? { ...DEFAULTS } : { ...current, on })
}

/** Whether a notice of this kind would still be shown. Counts nothing. */
export function linkedCopyNoticeAvailable(kind: LinkedCopyNoticeKind): boolean {
  const current = setting.get()
  return current.on && current[kind] < LINKED_NOTICE_LIMIT
}

/** Count one showing of `kind`, or false (counting nothing) when it stays quiet. */
export function takeLinkedCopyNotice(kind: LinkedCopyNoticeKind): boolean {
  if (!linkedCopyNoticeAvailable(kind)) return false
  const current = setting.get()
  setting.set({ ...current, [kind]: current[kind] + 1 })
  return true
}
