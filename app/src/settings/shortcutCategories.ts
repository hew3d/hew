/**
 * The nine categories of the Keyboard shortcuts page, and which one each
 * command belongs to (docs/design/settings-overhaul.md D33, section 4.2).
 * The command palette's own Tools and Actions groups are separate and do not
 * change. A command the page lists and this table omits fails a test: it
 * must not vanish from Settings.
 */

import { msg } from '@lingui/core/macro'
import type { MessageDescriptor } from '@lingui/core'

export type ShortcutCategoryId =
  | 'draw'
  | 'modify'
  | 'inspect'
  | 'camera'
  | 'file'
  | 'edit'
  | 'view'
  | 'window'
  | 'help'

/** The categories in the order the page shows them. */
export const SHORTCUT_CATEGORIES: readonly { id: ShortcutCategoryId; label: MessageDescriptor }[] = [
  { id: 'draw', label: msg`Draw` },
  { id: 'modify', label: msg`Modify` },
  { id: 'inspect', label: msg`Inspect` },
  { id: 'camera', label: msg`Camera` },
  { id: 'file', label: msg`File` },
  { id: 'edit', label: msg`Edit` },
  { id: 'view', label: msg`View` },
  { id: 'window', label: msg`Window` },
  { id: 'help', label: msg`Help` },
]

/** Command ids by category, whether or not this build lists them. */
// oxlint-disable lingui/no-unlocalized-strings -- command ids
export const CATEGORY_COMMANDS: Readonly<Record<ShortcutCategoryId, readonly string[]>> = {
  draw: [
    'tool-select', 'tool-line', 'tool-rectangle', 'tool-circle', 'tool-polygon', 'tool-arc', 'tool-axes',
    'draw-3d-text',
  ],
  modify: [
    'tool-pushpull', 'tool-follow-me', 'tool-offset', 'tool-move', 'tool-rotate', 'tool-scale', 'tool-flip',
    'tool-eraser', 'tool-slice', 'tool-edit-vertex', 'tool-paint', 'tool-position-texture', 'tool-fillet',
    'tool-chamfer', 'tool-loft', 'tool-skin', 'tool-revolve', 'tool-shell', 'tool-project',
    'tool-deform-twist', 'tool-deform-bend', 'tool-deform-taper', 'tool-deform-bend-path', 'tool-path-array',
  ],
  inspect: [
    'tool-tape-measure', 'tool-dimension', 'tool-protractor', 'tool-text', 'tool-section-plane', 'model-health',
  ],
  camera: [
    'tool-orbit', 'tool-pan', 'tool-zoom', 'tool-zoom-window', 'tool-position-camera', 'tool-look-around',
    'tool-walk', 'zoom-extents', 'toggle-parallel-projection', 'toggle-fly', 'view-top', 'view-bottom',
    'view-front', 'view-back', 'view-left', 'view-right', 'view-iso', 'view-home',
  ],
  file: [
    'new', 'open', 'import', 'import-image', 'export', 'print', 'save', 'save-as', 'revert-to-saved',
    'save-to-library-doc', 'purge-unused', 'close',
  ],
  edit: [
    'undo', 'redo', 'edit-select-all', 'edit-select-none', 'edit-invert-selection', 'edit-cut', 'edit-copy',
    'edit-paste', 'edit-paste-in-place', 'edit-paste-independent', 'edit-paste-linked', 'edit-delete',
    'edit-delete-guides', 'edit-hide', 'edit-unhide-last', 'edit-unhide-all', 'edit-rename', 'edit-group', 'edit-ungroup', 'edit-make-component', 'edit-place-copy',
    'edit-explode', 'edit-make-unique', 'edit-unlink', 'edit-unlink-all', 'edit-link-identical-copies',
    'edit-select-all-copies', 'edit-lock', 'edit-unlock-selected', 'edit-unlock-all', 'edit-flip-red',
    'edit-flip-green', 'edit-flip-blue', 'edit-union', 'edit-subtract', 'edit-intersect', 'save-to-library',
    'make-solid', 'smooth-off', 'smooth-1', 'smooth-2', 'smooth-3', 'bake-smooth', 'soften-edges',
  ],
  view: [
    'toggle-hide-rest', 'toggle-axes', 'toggle-part-axes', 'reset-axes', 'toggle-grid', 'toggle-guides', 'toggle-section-active',
    'toggle-xray', 'toggle-wireframe', 'toggle-realistic-materials', 'toggle-tangent-edges', 'scenes-add',
    'scenes-update', 'scenes-next', 'scenes-previous', 'scenes-transitions',
  ],
  window: [
    'toggle-tray', 'toggle-dock', 'toggle-compact-rail', 'toggle-model-info', 'toggle-materials',
    'toggle-components', 'toggle-tags', 'toggle-scenes', 'toggle-object-info', 'toggle-changes',
    'open-library', 'open-settings', 'open-palette', 'open-plugins',
  ],
  help: ['open-guide', 'report-bug', 'sent-reports', 'toggle-debug-log'],
}
// oxlint-enable lingui/no-unlocalized-strings

const CATEGORY_OF: ReadonlyMap<string, ShortcutCategoryId> = new Map(
  SHORTCUT_CATEGORIES.flatMap((c) => CATEGORY_COMMANDS[c.id].map((id) => [id, c.id] as const)),
)

/** The category of command `id`, or undefined for one the table omits. */
export function categoryOf(id: string): ShortcutCategoryId | undefined {
  return CATEGORY_OF.get(id)
}
