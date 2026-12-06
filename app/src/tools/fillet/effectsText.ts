import { plural, t } from '@lingui/core/macro'

/**
 * The words beside the cursor and in the notice for what a fillet edit
 * removed or converted (the Guiding Light: an adaptation larger than the
 * making tolerance is shown in the preview and said after the commit).
 *
 * Shared by the Fillet and Push/Pull tools.
 */

export interface BlendEffects {
  /** Ids of the neighbors the edit removes (or removed). */
  removed: readonly number[]
  /** Ids of the neighbors the edit leaves (or left) plain geometry. The
   *  edited blend itself is NOT counted here: see `ownConverted`. */
  converted: readonly number[]
  /** True when the edited blend itself ends plain geometry. */
  ownConverted: boolean
}

/** No effects at all. */
export const NO_EFFECTS: BlendEffects = { removed: [], converted: [], ownConverted: false }

/** Whether an edit removed or converted anything. */
export function hasEffects(e: BlendEffects): boolean {
  return e.removed.length > 0 || e.converted.length > 0 || e.ownConverted
}

/** Reads the lists a wasm report or preview carries. `own` is the id of the
 *  blend being edited, whose place in `converted` is its own conversion
 *  (null when the edit creates blends). */
export function effectsOf(
  removed: ArrayLike<number> | undefined,
  converted: ArrayLike<number> | undefined,
  own: number | null,
): BlendEffects {
  const r = removed === undefined ? [] : Array.from(removed)
  const all = converted === undefined ? [] : Array.from(converted)
  return {
    removed: r,
    converted: all.filter((id) => id !== own),
    ownConverted: own !== null && all.includes(own),
  }
}

/** Text beside the cursor while a preview is up, or null when the edit
 *  removes and converts nothing. One sentence per line. */
export function effectsPreviewText(e: BlendEffects): string | null {
  const lines: string[] = []
  if (e.ownConverted) lines.push(t`This fillet becomes plain geometry at this size`)
  const nr = e.removed.length
  if (nr > 0) {
    lines.push(plural(nr, { one: 'Also removes # fillet beside it', other: 'Also removes # fillets beside it' }))
  }
  const nc = e.converted.length
  if (nc > 0) {
    lines.push(
      plural(nc, { one: '# fillet beside it becomes plain geometry', other: '# fillets beside it become plain geometry' }),
    )
  }
  return lines.length === 0 ? null : lines.join('\n')
}

/** The notice after the commit, or null when there is nothing to say. */
export function effectsNoticeText(e: BlendEffects): string | null {
  const lines: string[] = []
  if (e.ownConverted) lines.push(t`This fillet is now plain geometry and can't be resized again. Undo brings it back.`)
  const nr = e.removed.length
  if (nr > 0) {
    lines.push(
      plural(nr, {
        one: 'Removed # fillet that no longer fits. Undo brings it back.',
        other: 'Removed # fillets that no longer fit. Undo brings them back.',
      }),
    )
  }
  const nc = e.converted.length
  if (nc > 0) {
    lines.push(
      plural(nc, {
        one: "# fillet is now plain geometry and can't be edited as a fillet. Undo brings it back.",
        other: "# fillets are now plain geometry and can't be edited as fillets. Undo brings them back.",
      }),
    )
  }
  return lines.length === 0 ? null : lines.join('\n')
}
