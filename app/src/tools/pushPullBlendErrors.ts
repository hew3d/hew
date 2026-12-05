/**
 * Push/Pull's wording for kernel refusals from a fillet or chamfer that a
 * push/pull move would have to rebuild. Most blend codes get their own
 * Push/Pull sentence here, written for a face move ("Try a shorter
 * distance"). Codes that have no move-specific sentence keep the Fillet
 * copy from `kernelErrorCopy/blend.ts` on purpose: their rows are `null`,
 * and PushPullTool falls back to `kernelErrorMessage`. Codes with no row at
 * all get the generic rebuild sentence.
 *
 * This table is consulted by PushPullTool before `kernelErrorMessage`. It is
 * deliberately not in `DESCRIPTIONS` or `BLEND_ERRORS`: those feed the
 * generated API copy, and Push/Pull's wording must not leak there.
 */

import { i18n } from '@lingui/core'
import { msg } from '@lingui/core/macro'
import type { MessageDescriptor } from '@lingui/core'
import { BLEND_ERRORS } from '../kernelErrorCopy/blend'

const FIT_AFTER_MOVE: MessageDescriptor = msg`The fillet here doesn't fit after that move. Try a shorter distance.`

/** A code with a `null` row falls through to `kernelErrorMessage`: the
 *  Fillet tool's existing text is what Push/Pull shows for it. */
export const PUSH_PULL_BLEND_ROWS: ReadonlyMap<string, MessageDescriptor | null> = new Map<string, MessageDescriptor | null>(Object.entries({
  RadiusTooLarge: FIT_AFTER_MOVE,
  ProfileTooWide: FIT_AFTER_MOVE,
  CornerRadiusTooLarge: FIT_AFTER_MOVE,
  Obstructed: msg`After that move, the fillet here would cut into other geometry. Try a shorter distance.`,
  UnsupportedEdge: msg`Push/Pull can't resize this fillet shape. Change it with the Fillet tool.`,
  BlendModified: null,
  DependentBlend: null,
  UnknownBlend: null,
  NonUniformInstance: null,
  BlendFacesFlush: null,
}))

/** Every other blend code: the fillet can't follow the move at all. */
const REBUILD_AFTER_MOVE: MessageDescriptor = msg`The fillet here can't be rebuilt after that move.`

/**
 * Push/Pull's text for a thrown kernel error code, or `null` when the caller
 * should fall back to `kernelErrorMessage`. Non-blend codes always return
 * `null`.
 */
export function pushPullBlendMessage(code: string): string | null {
  if (PUSH_PULL_BLEND_ROWS.has(code)) {
    const row = PUSH_PULL_BLEND_ROWS.get(code)
    return row === undefined || row === null ? null : i18n._(row)
  }
  if (Object.prototype.hasOwnProperty.call(BLEND_ERRORS, code)) return i18n._(REBUILD_AFTER_MOVE)
  return null
}
