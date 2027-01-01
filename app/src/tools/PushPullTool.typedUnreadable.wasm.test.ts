/**
 * Push/Pull against the real kernel: an unreadable typed depth is never
 * replaced by the pointer's, and a push that would leave nothing is shown
 * blocked before the click.
 */

import { readFile } from 'node:fs/promises'
import { resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import * as THREE from 'three'
import { beforeAll, describe, expect, it, vi } from 'vitest'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import { PushPullTool } from './PushPullTool'
import type { Scene as WasmScene } from '../wasm/loader'
import type { Ray } from '../viewport/math'
import { click, makeBox, on } from './staleGesture.kit'

beforeAll(async () => {
  const here = fileURLToPath(new URL('.', import.meta.url))
  await init({ module_or_path: await readFile(resolve(here, '../wasm/pkg/wasm_api_bg.wasm')) })
})

/** A ray from the side at height `z`. */
const side = (z: number): Ray => ({ origin: [5.5, 0.5, z], direction: [-1, 0, 0] })

const UNREADABLE = { code: 'TypedValueUnused', reason: 'Can\'t read “2,5,3”.' }

/** A unit box with a drag armed on its top face. */
function dragging() {
  const scene = new Scene()
  const box = makeBox(scene, 1)
  const onToast = vi.fn()
  const onMeasurement = vi.fn()
  const tool = new PushPullTool(scene as unknown as WasmScene, new THREE.Group(), vi.fn(), onToast, onMeasurement)
  click(tool, 0.5, 0.5)
  const move = (z: number) => tool.onPointerMove(on(0, 0, z, 'endpoint'), side(z))
  const down = (z: number) => tool.onPointerDown(on(0, 0, z, 'endpoint'), side(z))
  const type = (...keys: string[]) => { for (const k of keys) tool.onKey({ key: k } as KeyboardEvent) }
  const blocked = () => onMeasurement.mock.calls.at(-1)?.[1]?.blocked
  const top = () => scene.object_bounds(box)[5]
  return { scene, tool, onToast, move, down, type, blocked, top }
}

describe('Push/Pull: an unreadable typed depth', () => {
  it('a click leaves the box red and commits nothing', () => {
    const t = dragging()
    t.move(1.5)
    t.type('2', ',', '5', ',', '3')
    t.down(1.5)
    expect(t.top()).toBeCloseTo(1, 9)
    expect(t.blocked()).toEqual(UNREADABLE)
    expect(t.onToast).not.toHaveBeenCalled()
    expect(t.tool.capturingInput()).toBe(true)

    // Corrected, the same drag commits.
    t.type('Backspace', 'Backspace', 'Backspace', 'Backspace')
    t.down(1.5)
    expect(t.top()).toBeCloseTo(3, 9)
  })

  it('a click commits nothing from "1,000.5", which starts as a readable number', () => {
    const t = dragging()
    t.move(1.5)
    t.type('1', ',', '0', '0', '0', '.', '5')
    t.down(1.5)
    expect(t.top()).toBeCloseTo(1, 9)
    expect(t.blocked()?.code).toBe('TypedValueUnused')
  })

  it('the digit typed after that click replaces the kept text', () => {
    const t = dragging()
    t.move(1.5)
    t.type('2', ',', '5', ',', '3')
    t.down(1.5)
    t.type('2')
    t.down(1.5)
    expect(t.top()).toBeCloseTo(3, 9)
  })

  it('is red as it is typed, before any click', () => {
    const t = dragging()
    t.move(1.5)
    t.type('2', ',', '5', ',', '3')
    expect(t.blocked()).toEqual(UNREADABLE)
    t.move(1.6)
    expect(t.blocked()).toEqual(UNREADABLE)
  })

  it('a double-click does not repeat the last depth over it', () => {
    const t = dragging()
    t.move(1.5)
    t.down(1.5)
    click(t.tool, 0.5, 0.5, 1.5)
    const before = t.top()
    t.type('2', ',', '5', ',', '3')
    t.tool.onDoubleClick(null, side(1.5))
    expect(t.top()).toBeCloseTo(before, 9)
    expect(t.tool.capturingInput()).toBe(true)
  })
})

describe('Push/Pull: a push that would leave nothing', () => {
  const VANISH = 'Pushing that far would remove the whole object. Push a shorter distance, or delete the object instead.'

  it('shows the reason before the click, and the click does nothing', () => {
    const t = dragging()
    t.move(0)
    expect(t.tool.statusHint()).toBe(VANISH)
    expect(t.tool.hoverHint()).toBe(VANISH)
    t.down(0)
    expect(t.onToast).not.toHaveBeenCalled()
    expect(t.top()).toBeCloseTo(1, 9)
    expect(t.tool.capturingInput()).toBe(true)

    // Backing off commits.
    t.move(0.5)
    t.down(0.5)
    expect(t.top()).toBeCloseTo(0.5, 9)
  })

  it('blocks the same depth typed, and retyped after a commit', () => {
    const t = dragging()
    t.move(0.5)
    t.type('1', 'Enter')
    expect(t.onToast).not.toHaveBeenCalled()
    expect(t.top()).toBeCloseTo(1, 9)

    t.type('Backspace')
    t.down(0.5)
    t.type('1', 'Enter')
    expect(t.onToast).not.toHaveBeenCalled()
    expect(t.tool.statusHint()).toBe(VANISH)
    expect(t.top()).toBeCloseTo(0.5, 9)
  })
})
