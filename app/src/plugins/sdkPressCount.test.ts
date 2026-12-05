/**
 * The boot script's count of the person's presses in a plugin window
 * (`sdk/plugin/src/pressCount.ts`): each press is one pointer activation,
 * whether it arrives as a pointerdown, a mousedown alone (WebKitGTK after a
 * native dialog), or both.
 */

import { describe, expect, it } from 'vitest'
import { PRESS_MS, pressCount } from '../../../sdk/plugin/src/pressCount'

describe('a plugin window’s press count', () => {
  it('counts a mouse press once, and a bare mousedown on its own', () => {
    const p = pressCount()
    expect(p.pointerdown(100)).toBe(true)
    expect(p.mousedown(101)).toBe(false)
    p.pointerup(false)
    p.end()
    expect(p.mousedown(500)).toBe(true)
  })

  it('counts a tap once, its compatibility mousedown coming after the pointerup', () => {
    const p = pressCount()
    expect(p.pointerdown(100)).toBe(true)
    p.pointerup(true)
    expect(p.mousedown(180)).toBe(false)
    p.end()
  })

  it('a pointerdown with no mousedown after it does not swallow a later bare mousedown (F12)', () => {
    // The page prevented its pointerdown, so no mousedown followed.
    const p = pressCount()
    expect(p.pointerdown(100)).toBe(true)
    p.pointerup(false)
    // The next press arrives as a mousedown alone.
    expect(p.mousedown(2_000)).toBe(true)
  })

  it('nor does a touch that became a scroll, or a tap whose mousedown was prevented', () => {
    const scroll = pressCount()
    scroll.pointerdown(100)
    scroll.end()
    expect(scroll.mousedown(150)).toBe(true)
    const tap = pressCount()
    tap.pointerdown(100)
    tap.pointerup(true)
    tap.end()
    expect(tap.mousedown(150)).toBe(true)
  })

  it('a touch’s claim lasts no longer than PRESS_MS', () => {
    const p = pressCount()
    p.pointerdown(100)
    p.pointerup(true)
    expect(p.mousedown(100 + PRESS_MS + 1)).toBe(true)
  })

  it('a touch held longer than PRESS_MS still has its compatibility mousedown claimed', () => {
    const p = pressCount()
    expect(p.pointerdown(100)).toBe(true)
    p.pointerup(true, 100 + PRESS_MS + 500)
    expect(p.mousedown(100 + PRESS_MS + 600)).toBe(false)
    p.end()
  })
})
