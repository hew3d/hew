/**
 * What Hew changed while opening the current file — the app's read of
 * `Scene.load_notes_json()` and the copy it speaks with.
 *
 * Both counts are session-only: the kernel sets them on load and a save does
 * not write them, so reopening a saved file reports nothing. Pure over the
 * report, so it is tested without a kernel.
 */

import { plural } from '@lingui/core/macro'

export interface LoadNotes {
  /** Group nestings cut because a group was inside itself. */
  groupsUntangled: number
  /** Items that were listed by more than one group and now sit in one. */
  itemsInTwoGroups: number
}

export const NO_LOAD_NOTES: LoadNotes = { groupsUntangled: 0, itemsInTwoGroups: 0 }

function count(v: unknown): number {
  return typeof v === 'number' && Number.isFinite(v) && v > 0 ? Math.floor(v) : 0
}

/** Parses `load_notes_json`; anything malformed reads as "nothing changed". */
export function parseLoadNotes(json: string | undefined | null): LoadNotes {
  if (json === undefined || json === null) return NO_LOAD_NOTES
  let raw: unknown
  try {
    raw = JSON.parse(json)
  } catch {
    return NO_LOAD_NOTES
  }
  if (raw === null || typeof raw !== 'object' || Array.isArray(raw)) return NO_LOAD_NOTES
  const r = raw as Record<string, unknown>
  return { groupsUntangled: count(r.groups_untangled), itemsInTwoGroups: count(r.items_in_two_groups) }
}

/** The scene's report. A kernel without the call, or one that throws, has
 *  nothing to say. */
export function readLoadNotes(scene: object): LoadNotes {
  // Typed loosely on purpose: an older or other wasm build has no such export.
  const s = scene as { load_notes_json?: () => string }
  try {
    return typeof s.load_notes_json === 'function' ? parseLoadNotes(s.load_notes_json()) : NO_LOAD_NOTES
  } catch {
    return NO_LOAD_NOTES
  }
}

export function untangledText(n: number): string {
  return plural(n, {
    one: '# group was nested inside itself, so Hew moved it to the top level. Nothing was deleted.',
    other: '# groups were nested inside themselves, so Hew moved them to the top level. Nothing was deleted.',
  })
}

export function itemsInTwoGroupsText(n: number): string {
  return plural(n, {
    one: '# item was listed more than once in the file’s groups, so Hew kept it in one place. Nothing was deleted.',
    other: '# items were listed more than once in the file’s groups, so Hew kept each in one place. Nothing was deleted.',
  })
}

/** The sentences to show, untangle first; a zero count says nothing. */
export function loadNotesLines(notes: LoadNotes): string[] {
  const lines: string[] = []
  if (notes.groupsUntangled > 0) lines.push(untangledText(notes.groupsUntangled))
  if (notes.itemsInTwoGroups > 0) lines.push(itemsInTwoGroupsText(notes.itemsInTwoGroups))
  return lines
}
