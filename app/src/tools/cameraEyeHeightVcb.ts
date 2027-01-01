/**
 * cameraEyeHeightVcb — shared VCB (measurements-box) typed-entry logic for
 * eye height, common to `PositionCameraTool`/`LookAroundTool`/`WalkTool`
 * (docs/design/camera.md §4: eye height is VCB-editable in all three, and
 * the SAME session-shared value). Factored out once rather than tripled.
 *
 * Digit/period keys are captured unconditionally (there is no tool-switch
 * shortcut that is a bare digit); every other length-grammar key (unit
 * suffixes, quote marks, Backspace, Enter) is captured only once a digit has
 * already started the buffer — mirroring `Viewport.tsx`'s
 * `handleFovEntryKey` (the Zoom tool's own typed-FOV entry), which exists
 * precisely to avoid swallowing bare-letter tool shortcuts (`M` for Move,
 * `Spc` for Select, etc.) while idle. No three.js or DOM imports — fully
 * testable in Node/vitest.
 */

import { editLengthBuffer, isLengthInputKey } from './moveInput'
import { cantReadEntry, isSymbolEntryKey, notPositive, noteTypedAttempt, typedEntryBlocked, typeInto, typedLengthReadout } from './typedEntry'
import type { BlockedEntry } from './types'
import { parseTypedLength, type LengthFormat } from '../settings/units'

/** The keys that can open an entry. The minus is one of them so that "-1"
 *  is refused whole rather than read as the height 1 (no shortcut is bound
 *  to it, so it reaches the tool without being captured). */
const OPENING_KEY_RE = /^[0-9.,-]$/

/** Whether `key` should be routed into the eye-height VCB buffer, given the
 * buffer's current contents `typed` (see the module doc for the
 * digit-first/letter-after-start rule). */
export function eyeHeightCapturesKey(typed: string, key: string): boolean {
  if (/^[0-9.,]$/.test(key)) return true
  if (typed === '') return false
  return isLengthInputKey(key) || key === 'Enter'
}

/** Result of handling one keydown against the eye-height VCB buffer. */
export interface EyeHeightKeyResult {
  /** The buffer's new contents (`''` after a commit or a key this module
   * doesn't recognize). */
  typed: string
  /** The newly committed eye height (meters), or `null` if this keystroke
   * didn't commit one (anything but a valid `Enter`). Always `> 0` when
   * non-null — an invalid or non-positive typed value commits nothing
   * and sets `refusal`. */
  committed: number | null
  /** Why an `Enter` committed nothing, as toast text; otherwise `null`. */
  refusal: string | null
  /** Status-bar measurement readout for the buffer's new contents. */
  readout: string
  /** Present when that readout is red: text that cannot be read. */
  blocked?: BlockedEntry
}

/** Handles one keydown against the eye-height VCB. Callers should only call
 * this when `eyeHeightCapturesKey(typed, ev.key)` is true (or when routing
 * unconditionally from a dedicated eye-height entry point); an
 * unrecognized key is a no-op that returns `typed` unchanged. */
export function eyeHeightHandleKey(typed: string, key: string, format: LengthFormat): EyeHeightKeyResult {
  const shown = (next: string, refusal: string | null = null, blocked = typedEntryBlocked(next, 'length', format)): EyeHeightKeyResult => ({
    typed: next,
    committed: null,
    refusal,
    readout: typedLengthReadout(next, format),
    ...(blocked === undefined ? {} : { blocked }),
  })
  if (key === 'Enter') {
    // A very long number overflows to Infinity: it cannot be read as a height.
    const parsed = parseTypedLength(typed)
    const meters = parsed !== null && Number.isFinite(parsed) ? parsed : null
    if (meters !== null && meters > 0) return { typed: '', committed: meters, refusal: null, readout: '' }
    // A refused entry stays, so that Backspace corrects it rather than
    // falling through to Delete. A lone sign or mark is cleared.
    if (meters !== null) return shown(typed, notPositive(typed))
    if (!/\d/.test(typed)) return shown('')
    noteTypedAttempt()
    return shown(typed, null, cantReadEntry(typed))
  }
  if (OPENING_KEY_RE.test(key) || (typed !== '' && (isLengthInputKey(key) || isSymbolEntryKey(typed, key)))) {
    return shown(typeInto(typed, key, (b, k) => editLengthBuffer(b, k, format)))
  }
  return shown(typed)
}
