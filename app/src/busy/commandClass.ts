/**
 * Which commands run while a plugin command holds the document
 * (docs/design/lost-actions.md D1 to D5).
 *
 * A command is `live` only if it completes while the document is busy and
 * changes neither the model, the selection, the clipboard, the saved file,
 * the saved view state, nor which document is open. Everything else is
 * `blocked`, and so is an id the table does not name.
 *
 * Ids are the funnel's payload strings (`menuActionRef` in App.tsx). Every
 * id is written out here; `commandClass.test.ts` fails when one is minted
 * anywhere without an entry, and `commandClass.live.test.tsx` runs every
 * `live` one against the held kernel.
 */

import { useBusyReason } from '../panels/busyReason'

export type BusyClass = 'live' | 'blocked'

// oxlint-disable lingui/no-unlocalized-strings -- command ids and class names, never shown
const CLASSES: Readonly<Record<string, BusyClass>> = {
  // ---- File ----
  'new': 'blocked',
  'open': 'blocked',
  'revert-to-saved': 'blocked',
  'close': 'blocked',
  'save': 'blocked',
  'save-as': 'blocked',
  'import': 'blocked',
  'import-image': 'blocked',
  'export': 'blocked',
  'print': 'blocked',
  // Its dialog writes the camera into the document.
  'open-on-phone': 'blocked',
  'save-to-library': 'blocked',
  'save-to-library-doc': 'blocked',
  'purge-unused': 'blocked',

  // ---- Undo, Redo, the clipboard ----
  'undo': 'blocked',
  'redo': 'blocked',
  'edit-cut': 'blocked',
  'edit-copy': 'blocked',
  'edit-paste': 'blocked',
  'edit-paste-in-place': 'blocked',
  'edit-paste-independent': 'blocked',
  'edit-paste-linked': 'blocked',

  // ---- Selection and edit context ----
  'edit-select-all': 'blocked',
  'edit-select-none': 'blocked',
  'edit-invert-selection': 'blocked',
  'edit-select-all-copies': 'blocked',
  'enter-context': 'blocked',

  // ---- Edit and Object verbs ----
  'edit-delete': 'blocked',
  'edit-delete-guides': 'blocked',
  'edit-group': 'blocked',
  'edit-ungroup': 'blocked',
  'ungroup': 'blocked',
  'edit-make-component': 'blocked',
  'edit-place-copy': 'blocked',
  'edit-explode': 'blocked',
  'explode-instance': 'blocked',
  'edit-make-unique': 'blocked',
  'make-unique': 'blocked',
  'edit-unlink': 'blocked',
  'edit-unlink-all': 'blocked',
  'edit-link-identical-copies': 'blocked',
  'edit-lock': 'blocked',
  'edit-unlock-selected': 'blocked',
  'edit-unlock-all': 'blocked',
  'edit-hide': 'blocked',
  'edit-unhide-last': 'blocked',
  'edit-unhide-all': 'blocked',
  'edit-rename': 'blocked',
  'edit-flip-red': 'blocked',
  'edit-flip-green': 'blocked',
  'edit-flip-blue': 'blocked',
  'edit-union': 'blocked',
  'edit-subtract': 'blocked',
  'edit-intersect': 'blocked',
  'make-solid': 'blocked',
  'smooth-off': 'blocked',
  'smooth-1': 'blocked',
  'smooth-2': 'blocked',
  'smooth-3': 'blocked',
  'bake-smooth': 'blocked',
  'soften-edges': 'blocked',
  'draw-3d-text': 'blocked',

  // ---- Tools that read or write the model ----
  'tool-select': 'blocked',
  'tool-line': 'blocked',
  'tool-rectangle': 'blocked',
  'tool-circle': 'blocked',
  'tool-polygon': 'blocked',
  'tool-arc': 'blocked',
  'tool-pushpull': 'blocked',
  'tool-follow-me': 'blocked',
  'tool-revolve': 'blocked',
  'tool-loft': 'blocked',
  'tool-skin': 'blocked',
  'tool-deform-twist': 'blocked',
  'tool-deform-bend': 'blocked',
  'tool-deform-taper': 'blocked',
  'tool-deform-bend-path': 'blocked',
  'tool-offset': 'blocked',
  'tool-fillet': 'blocked',
  'tool-chamfer': 'blocked',
  'tool-path-array': 'blocked',
  'tool-shell': 'blocked',
  'tool-project': 'blocked',
  'tool-eraser': 'blocked',
  'tool-paint': 'blocked',
  'tool-position-texture': 'blocked',
  'tool-move': 'blocked',
  'tool-rotate': 'blocked',
  'tool-scale': 'blocked',
  'tool-flip': 'blocked',
  'tool-tape-measure': 'blocked',
  'tool-dimension': 'blocked',
  'tool-protractor': 'blocked',
  'tool-slice': 'blocked',
  'tool-section-plane': 'blocked',
  'tool-edit-vertex': 'blocked',
  'tool-axes': 'blocked',
  'tool-text': 'blocked',

  // ---- Camera tools, views, projection, Fly ----
  'tool-orbit': 'live',
  'tool-pan': 'live',
  'tool-zoom': 'live',
  'tool-zoom-window': 'live',
  'tool-position-camera': 'live',
  'tool-walk': 'live',
  'tool-look-around': 'live',
  'zoom-extents': 'live',
  'view-top': 'live',
  'view-bottom': 'live',
  'view-front': 'live',
  'view-back': 'live',
  'view-left': 'live',
  'view-right': 'live',
  'view-iso': 'live',
  'view-home': 'live',
  'toggle-parallel-projection': 'live',
  'toggle-fly': 'live',

  // ---- Display toggles ----
  'toggle-grid': 'live',
  'toggle-guides': 'live',
  'toggle-xray': 'live',
  'toggle-wireframe': 'live',
  'toggle-tangent-edges': 'live',
  'toggle-part-axes': 'live',
  'toggle-hide-rest': 'live',
  'toggle-realistic-materials': 'live',
  // The document records these two.
  'toggle-axes': 'blocked',
  'toggle-section-active': 'blocked',
  'reset-axes': 'blocked',

  // ---- Scenes ----
  'scenes-add': 'blocked',
  'scenes-update': 'blocked',
  'scenes-next': 'blocked',
  'scenes-previous': 'blocked',
  // A setting of this computer, not of the document.
  'scenes-transitions': 'live',

  // ---- Panels and chrome ----
  'toggle-model-info': 'live',
  'toggle-object-info': 'live',
  'toggle-materials': 'live',
  'toggle-components': 'live',
  'toggle-tags': 'live',
  'toggle-scenes': 'live',
  'toggle-changes': 'live',
  'toggle-tray': 'live',
  'toggle-compact-rail': 'live',
  'toggle-dock': 'live',
  'toggle-debug-log': 'live',

  // ---- Windows and dialogs that only open ----
  'open-settings': 'live',
  'open-guide': 'live',
  'report-bug': 'live',
  'sent-reports': 'live',
  'open-palette': 'live',
  'open-library': 'live',
  'open-plugins': 'live',
  'toggle-library': 'live',
  'model-health': 'live',
}

/** Ids that carry their target after the prefix. */
const FAMILIES: ReadonlyArray<readonly [prefix: string, cls: BusyClass]> = [
  ['plugin:', 'blocked'],
  // Shows or hides a plugin's toolbar.
  ['plugin-toolbar:', 'live'],
  ['jump-node:', 'blocked'],
  ['jump-tag:', 'blocked'],
  ['insert-library:', 'blocked'],
]
// oxlint-enable lingui/no-unlocalized-strings

function lookup(id: string): BusyClass | undefined {
  if (Object.prototype.hasOwnProperty.call(CLASSES, id)) return CLASSES[id]
  return FAMILIES.find(([prefix]) => id.startsWith(prefix))?.[1]
}

/** The class of command `id`; an id the table does not name is `blocked`. */
export function busyClass(id: string): BusyClass {
  return lookup(id) ?? 'blocked'
}

/** Whether the table names `id`, by itself or by its family. */
export function isClassified(id: string): boolean {
  return lookup(id) !== undefined
}

/** Whether command `id` is blocked, given whether the document is busy now.
 *  A caller holding the scene passes `getBusy() !== null || scene.busy()`. */
export function busyBlocks(id: string, busyNow: boolean): boolean {
  return busyNow && busyClass(id) === 'blocked'
}

/** The reason command `id` is blocked right now, for its control to show;
 *  `undefined` when it can run. */
export function useBusyBlock(id: string): string | undefined {
  const reason = useBusyReason()
  return busyBlocks(id, reason !== undefined) ? reason : undefined
}
