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

/** `ev` as the active tool should read it: the typed-value key in place of a
 *  shifted character while the tool's Shift lock is engaged, else `ev`. */
export function keyForLockedGesture(
  ev: KeyboardEvent, tool: Pick<Tool, 'shiftLockEngaged' | 'typedEntry'>,
): KeyboardEvent {
  if (!ev.shiftKey || tool.shiftLockEngaged?.() !== true) return ev
  const typed = tool.typedEntry?.() ?? ''
  // Feet already entered: the US quote key means the inches after them.
  if (ev.code === 'Quote' && ev.key === '"' && typed.includes("'")) return ev
  const marks = LENGTH_SYSTEM_OF[getLengthUnit()] === 'imperial' && /[0-9]/.test(typed)
  const key = shiftedEntryKey(ev.key, ev.code, marks)
  return key === null
    ? ev
    : new KeyboardEvent('keydown', { key, code: ev.code, shiftKey: true, repeat: ev.repeat, cancelable: true })
}
