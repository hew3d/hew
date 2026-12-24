/**
 * Keys that did not happen in this document: the keymap's second entry
 * point, for a key press another frame reports by its raw fields.
 *
 * Such a key goes through the same steps a real one does in
 * `useKeymapDispatch` (`dispatch.ts`'s guards, the keymap's chord rules, the
 * mounted dispatcher's options and its `run`), and then through a closed
 * table of what a reported key may run, by command, not by chord:
 *
 * - `always`: the tool commands, and the camera moves that write nothing
 *   into the document;
 * - `history`: Undo and Redo, and the Scene commands that write into the
 *   document without an undo entry, as a mutating command on the bus does;
 *   only when the caller says history is allowed;
 * - `unfocused`: Delete and Cut; only when the caller says nothing in the
 *   frame that reported the key had the focus;
 * - `never`: everything the table does not name, Save, New, Open, Close,
 *   Print and Export among them.
 *
 * No keyboard event is made or dispatched: the command runs through the
 * dispatcher's `run`, as a menu click does.
 */

import { getBusy, pulseBusy } from '../api/busyState'
import { busyBlocks } from '../busy/commandClass'
import { TOOL_ACTIONS } from '../tools/toolActions'
import { resolveKeydown, type KeydownFields } from './dispatch'
import { dispatchContext, mountedDispatchOptions } from './useKeymap'

/** A key press as another frame reports it: `KeyboardEvent`'s fields. */
export interface ForwardedKey {
  key: string
  code: string
  keyCode: number
  alt: boolean
  ctrl: boolean
  meta: boolean
  shift: boolean
  repeat: boolean
  isComposing: boolean
}

/** What a reported key may do with a command. */
export type ForwardClass = 'always' | 'history' | 'unfocused' | 'never'

/* oxlint-disable lingui/no-unlocalized-strings -- command ids, never shown */
/** Camera commands: each moves the camera and writes nothing into the
 *  document. `toggle-axes` (view style) and `toggle-fly` (its keys are the
 *  viewport's own and are never reported) are not among them. */
const NAVIGATION = [
  'zoom-extents',
  'view-top',
  'view-bottom',
  'view-front',
  'view-back',
  'view-left',
  'view-right',
  'view-iso',
  'view-home',
  'toggle-parallel-projection',
] as const

/** Undo and Redo, and what writes Scene state into the document with no
 *  undo entry (applying a Scene writes hidden tags and nodes, the section
 *  plane and the view style). */
const HISTORY = ['undo', 'redo', 'scenes-next', 'scenes-previous', 'scenes-add', 'scenes-update'] as const

/** What removes the model's selection, on the person's own key (R55). */
const UNFOCUSED = ['edit-delete', 'edit-cut'] as const
/* oxlint-enable lingui/no-unlocalized-strings */

const TABLE: ReadonlyMap<string, ForwardClass> = new Map<string, ForwardClass>([
  ...TOOL_ACTIONS.map((a): [string, ForwardClass] => [a.id, 'always']),
  ...NAVIGATION.map((id): [string, ForwardClass] => [id, 'always']),
  ...HISTORY.map((id): [string, ForwardClass] => [id, 'history']),
  ...UNFOCUSED.map((id): [string, ForwardClass] => [id, 'unfocused']),
])

/** What a reported key may do with command `id`: `never` for anything the
 *  table does not name exactly. */
export function forwardClassOf(id: string): ForwardClass {
  return TABLE.get(id) ?? 'never'
}

/**
 * Runs the command a reported key stands for, if the mounted dispatcher
 * would run it for a real key and the table allows it; `allowHistory` is
 * whether `history` commands may run, and `nothingFocused` whether
 * `unfocused` ones may (not when absent). Returns the command id it ran, or
 * null when it ran nothing (no dispatcher is mounted, a guard stopped the
 * key, the key names no command, or the table refuses it).
 */
export function dispatchForwardedKey(key: ForwardedKey, options: { allowHistory: boolean; nothingFocused?: boolean }): string | null {
  const o = mountedDispatchOptions()
  if (o === null) return null
  const fields: KeydownFields = {
    key: key.key,
    code: key.code,
    keyCode: key.keyCode,
    ctrlKey: key.ctrl,
    altKey: key.alt,
    shiftKey: key.shift,
    metaKey: key.meta,
    isComposing: key.isComposing,
    // Never a text field of this document.
    target: null,
  }
  const res = resolveKeydown(fields, dispatchContext(o))
  if (res.kind !== 'run') return null
  if (o.allow !== undefined && !o.allow(res.id)) return null
  const cls = forwardClassOf(res.id)
  if (cls === 'never' || (cls === 'history' && !options.allowHistory) || (cls === 'unfocused' && options.nothingFocused !== true)) return null
  // A plugin command holds the document: say so rather than run it.
  if (busyBlocks(res.id, o.busyNow?.() ?? getBusy() !== null)) {
    pulseBusy()
    return null
  }
  o.run(res.id)
  return res.id
}
