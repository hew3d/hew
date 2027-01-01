/**
 * 3D mouse buttons — which command each device button runs, set in the
 * Settings ▸ 3D Mouse pane and run by App.tsx (keymap/useSpaceMouseButtons).
 *
 * A device reports its buttons by number, and the numbers are the device's
 * own: neither how many there are nor how they are numbered can be told in
 * advance (a device may claim the buttons of the model it emulates), so a
 * button is added by pressing it. The command is a command palette id, the
 * same ids the keymap binds; an empty command is a button added but not
 * yet given one. Kept apart from the other 3D mouse settings so Restore
 * Defaults there leaves them alone, and empty by default.
 *
 * Persistence and cross-window sync come from the shared factory in
 * `view.ts`: localStorage under `hew.settings.spaceMouseButtons` (as JSON),
 * the Tauri 'settings-changed' event under the payload key
 * `spaceMouseButtons`, and the browser 'storage' event for web tabs.
 */

import { makeSetting } from './view'

export interface SpaceMouseButtonBinding {
  /** The button's number, as the device reports it. */
  button: number
  /** A command palette id; empty when none is chosen yet. */
  command: string
}

/** Parses a persisted (JSON text) or broadcast (array) value, sorted by
 * button and one entry per button; malformed entries are dropped. */
export function parseSpaceMouseButtons(raw: unknown): SpaceMouseButtonBinding[] | undefined {
  let list: unknown = raw
  if (typeof raw === 'string') {
    try {
      list = JSON.parse(raw)
    } catch {
      return undefined
    }
  }
  if (!Array.isArray(list)) return undefined
  const byButton = new Map<number, string>()
  for (const item of list as unknown[]) {
    if (typeof item !== 'object' || item === null) continue
    const { button, command } = item as Record<string, unknown>
    if (typeof button !== 'number' || !Number.isInteger(button) || typeof command !== 'string') continue
    if (!byButton.has(button)) byButton.set(button, command)
  }
  return [...byButton].sort((a, b) => a[0] - b[0]).map(([button, command]) => ({ button, command }))
}

const spaceMouseButtons = makeSetting<SpaceMouseButtonBinding[]>(
  'hew.settings.spaceMouseButtons',
  'spaceMouseButtons',
  [],
  parseSpaceMouseButtons,
  (v) => JSON.stringify(v),
)
export const getSpaceMouseButtons = spaceMouseButtons.get
export const subscribeSpaceMouseButtons = spaceMouseButtons.subscribe

/** Replaces the bindings, sorted by button, one entry per button. */
export function setSpaceMouseButtons(list: readonly SpaceMouseButtonBinding[]): void {
  spaceMouseButtons.set(parseSpaceMouseButtons(list) ?? [])
}

/** The command a button runs, if it has one. */
export function commandForButton(button: number): string | undefined {
  const command = getSpaceMouseButtons().find((b) => b.button === button)?.command
  return command === undefined || command === '' ? undefined : command
}
