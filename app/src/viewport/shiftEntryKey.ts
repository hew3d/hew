/**
 * The typed-value key under a Shift lock. While Shift holds a gesture to a
 * direction, the number row arrives shifted ("@" for 2 on a US layout), so
 * the physical key says which digit, decimal point, separator or minus was
 * meant. Only for a gesture whose lock is engaged (`Tool.shiftLockEngaged`):
 * everywhere else a shifted character is what was typed.
 *
 * The fraction slash and the feet mark have no digit of their own to yield
 * to, so they are read too. A quote or slash on the number row (UK and
 * German layouts) stays itself only where a length can take it: an imperial
 * format with a digit already entered.
 */

import type { DecimalMark } from '../settings/decimalMark'
import type { Tool } from '../tools/types'
import { getLengthUnit, LENGTH_SYSTEM_OF } from '../settings/units'

/** The entry character a shifted `key` on physical key `code` stands for, or
 *  null to leave the key as it is. `marks` says an inch mark or a fraction
 *  slash can follow what has been typed. */
export function shiftedEntryKey(key: string, code: string, marks = false): string | null {
  // A named key (the keypad with NumLock off) is never an entry character.
  if (key.length !== 1 || /^[0-9.,-]$/.test(key)) return null
  const digit = /^(?:Digit|Numpad)([0-9])$/.exec(code)
  if (digit !== null) return marks && (key === '"' || key === '/') ? null : digit[1]
  // "_" sits on the minus key of most layouts, wherever that key is.
  if (key === '_' || code === 'NumpadSubtract') return '-'
  if ((code === 'Period' && (key === '>' || key === ':')) || code === 'NumpadDecimal') return '.'
  if ((code === 'Comma' && (key === '<' || key === ';')) || (code === 'KeyM' && key === '?')) return ','
  if (code === 'Slash' && key === '?') return '/'
  // The US quote key: feet, since a bare imperial number is inches already.
  if (code === 'Quote' && key === '"') return "'"
  return null
}

/** The character the Shift lock of `tool` makes of `ev`, or null where the
 *  key stands as it is. */
function lockedKey(
  ev: Pick<KeyboardEvent, 'key' | 'code' | 'shiftKey'>, tool: LockedTool,
): string | null {
  if (!ev.shiftKey || tool.shiftLockEngaged?.() !== true) return null
  const typed = tool.typedEntry?.() ?? ''
  // Feet already entered: the US quote key means the inches after them.
  if (ev.code === 'Quote' && ev.key === '"' && typed.includes("'")) return null
  const marks = LENGTH_SYSTEM_OF[getLengthUnit()] === 'imperial' && /[0-9]/.test(typed)
  return shiftedEntryKey(ev.key, ev.code, marks)
}

/** `ev` as the active tool should read it: the typed-value key in place of a
 *  shifted character while the tool's Shift lock is engaged, else `ev`. */
export function keyForLockedGesture(ev: KeyboardEvent, tool: LockedTool): KeyboardEvent {
  const key = lockedKey(ev, tool)
  return key === null
    ? ev
    : new KeyboardEvent('keydown', { key, code: ev.code, shiftKey: true, repeat: ev.repeat, cancelable: true })
}

/** What a tool or a Viewport-level entry receives for a key press: the raw
 *  event's fields with `key` translated. */
export interface TypedKey {
  key: string
  code: string
  shiftKey: boolean
  ctrlKey: boolean
  metaKey: boolean
  altKey: boolean
  repeat: boolean
  target: EventTarget | null
  preventDefault(): void
  stopPropagation(): void
}

/** The tool of a capturing branch, whose Shift lock the key may be under. */
export type LockedTool = Pick<Tool, 'shiftLockEngaged' | 'typedEntry'>

/** The key a typed entry should see for raw key press `ev`. `tool` is given
 *  in the capturing branch only. The caller leaves a field's or dialog's keys
 *  alone. */
export function translateTypedKey(
  ev: Pick<KeyboardEvent, 'key' | 'code' | 'shiftKey' | 'ctrlKey' | 'metaKey' | 'altKey'>,
  mark: DecimalMark,
  tool?: LockedTool | null,
): string {
  if (ev.ctrlKey || ev.metaKey || ev.altKey) return ev.key
  const key = (tool ? lockedKey(ev, tool) : null) ?? ev.key
  // The keypad's decimal key is a decimal point whatever the layout prints
  // on it. With NumLock off it is a named key and stays one.
  if ((ev.code === 'NumpadDecimal' || ev.code === 'NumpadComma') && (key === '.' || key === ',')) return '.'
  // ";" separates list values in every setting, so a comma the mark setting
  // reads as the decimal mark is only one that was typed as a comma.
  if (key === ';') return ','
  return mark === ',' && key === ',' ? '.' : key
}

/** `ev` as a typed entry receives it. */
export function typedKeyEvent(ev: KeyboardEvent, mark: DecimalMark, tool?: LockedTool | null): TypedKey {
  return {
    key: translateTypedKey(ev, mark, tool),
    code: ev.code,
    shiftKey: ev.shiftKey,
    ctrlKey: ev.ctrlKey,
    metaKey: ev.metaKey,
    altKey: ev.altKey,
    repeat: ev.repeat,
    target: ev.target,
    preventDefault: () => ev.preventDefault(),
    stopPropagation: () => ev.stopPropagation(),
  }
}
