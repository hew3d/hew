// @vitest-environment jsdom
/** The typed-key translation: Shift lock, keypad decimal, ";", then ",". */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { getLengthUnit, setLengthUnit, type LengthFormat } from '../settings/units'
import { translateTypedKey, typedKeyEvent, type LockedTool } from './shiftEntryKey'

const lock = (typed = '', engaged = true): LockedTool => ({ shiftLockEngaged: () => engaged, typedEntry: () => typed })

const press = (key: string, code: string, mods: Partial<KeyboardEventInit> = {}) =>
  new KeyboardEvent('keydown', { key, code, cancelable: true, ...mods })

let before: LengthFormat
beforeEach(() => {
  before = getLengthUnit()
  setLengthUnit('m')
})
afterEach(() => setLengthUnit(before))

describe('without a Shift lock', () => {
  it.each<[string, string, string, string]>([
    // key, code, Period, Comma
    [',', 'Comma', ',', '.'],
    ['.', 'Period', '.', '.'],
    [';', 'Semicolon', ',', ','],
    [';', 'Comma', ',', ','], // German Shift+comma
    ['.', 'NumpadDecimal', '.', '.'],
    [',', 'NumpadDecimal', '.', '.'], // German layout
    ['.', 'NumpadComma', '.', '.'],
    [',', 'NumpadComma', '.', '.'],
    ['Delete', 'NumpadDecimal', 'Delete', 'Delete'], // NumLock off
    ['5', 'Digit5', '5', '5'],
    ['x', 'KeyX', 'x', 'x'],
    ['<', 'Comma', '<', '<'],
    ['Enter', 'Enter', 'Enter', 'Enter'],
    ['Backspace', 'Backspace', 'Backspace', 'Backspace'],
  ])('%s on %s is %s in Period and %s in Comma', (key, code, period, comma) => {
    expect(translateTypedKey(press(key, code), '.')).toBe(period)
    expect(translateTypedKey(press(key, code), ',')).toBe(comma)
  })

  it.each(['ctrlKey', 'metaKey', 'altKey'] as const)('translates nothing with %s held', (mod) => {
    for (const [key, code] of [[',', 'Comma'], [';', 'Semicolon'], [',', 'NumpadDecimal']]) {
      expect(translateTypedKey(press(key, code, { [mod]: true }), ',')).toBe(key)
    }
  })
})

describe('under a Shift lock', () => {
  it.each<[string, string, string, string, string]>([
    // layout and key, key, code, Period, Comma
    ['US comma key', '<', 'Comma', ',', '.'],
    ['German comma key', ';', 'Comma', ',', '.'],
    ['French comma key', '?', 'KeyM', ',', '.'],
    ['US period key', '>', 'Period', '.', '.'],
    ['German period key', ':', 'Period', '.', '.'],
    ['US digit row', '@', 'Digit2', '2', '2'],
    ['German digit row', '"', 'Digit2', '2', '2'],
    ['US minus key', '_', 'Minus', '-', '-'],
    ['keypad decimal', ',', 'NumpadDecimal', '.', '.'],
    ['US semicolon key', ':', 'Semicolon', ':', ':'],
  ])('%s: %s on %s is %s in Period and %s in Comma', (_layout, key, code, period, comma) => {
    const ev = press(key, code, { shiftKey: true })
    expect(translateTypedKey(ev, '.', lock())).toBe(period)
    expect(translateTypedKey(ev, ',', lock())).toBe(comma)
  })

  it('reads no shifted character when the lock is not engaged', () => {
    expect(translateTypedKey(press('<', 'Comma', { shiftKey: true }), ',', lock('', false))).toBe('<')
    // Still a list separator: ";" is translated with or without a lock.
    expect(translateTypedKey(press(';', 'Comma', { shiftKey: true }), ',', lock('', false))).toBe(',')
  })

  it('reads no shifted character outside the capturing branch', () => {
    expect(translateTypedKey(press('<', 'Comma', { shiftKey: true }), '.')).toBe('<')
  })

  it('keeps the feet rule of the lock map', () => {
    setLengthUnit('arch')
    expect(translateTypedKey(press('"', 'Quote', { shiftKey: true }), '.', lock('5'))).toBe("'")
    expect(translateTypedKey(press('"', 'Quote', { shiftKey: true }), '.', lock("5'6"))).toBe('"')
  })
})

describe('typedKeyEvent', () => {
  /** The typed key built while the raw event is being dispatched, as in onKeyDown. */
  const through = (raw: KeyboardEvent) => {
    const target = document.createElement('div')
    document.body.appendChild(target)
    let typed: ReturnType<typeof typedKeyEvent> | undefined
    let thrown: unknown
    // A listener's throw does not reach dispatchEvent's caller: carry it out.
    target.addEventListener('keydown', (ev) => {
      try {
        typed = typedKeyEvent(ev, ',')
      } catch (err) {
        thrown = err
      }
    })
    target.dispatchEvent(raw)
    target.remove()
    if (thrown !== undefined) throw thrown
    return { typed: typed!, target }
  }

  it('carries the translated key and the raw event\'s other fields', () => {
    const { typed, target } = through(press(',', 'Comma', { shiftKey: true, repeat: true }))
    expect(typed).toMatchObject({ key: '.', code: 'Comma', shiftKey: true, ctrlKey: false, metaKey: false, altKey: false, repeat: true })
    expect(typed.target).toBe(target)
  })

  it('carries the modifiers of a chord, untranslated', () => {
    const { typed } = through(press(',', 'Comma', { ctrlKey: true, metaKey: true, altKey: true }))
    expect(typed).toMatchObject({ key: ',', ctrlKey: true, metaKey: true, altKey: true })
  })

  it('preventDefault and stopPropagation reach the raw event', () => {
    const raw = press(';', 'Semicolon')
    const stop = vi.spyOn(raw, 'stopPropagation')
    const { typed } = through(raw)
    typed.preventDefault()
    typed.stopPropagation()
    expect(raw.defaultPrevented).toBe(true)
    expect(stop).toHaveBeenCalled()
  })

  it('applies the lock of the tool it is given', () => {
    expect(typedKeyEvent(press('<', 'Comma', { shiftKey: true }), '.', lock()).key).toBe(',')
  })
})
