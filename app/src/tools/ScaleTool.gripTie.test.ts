/**
 * Implementer-written (not an independent oracle): ScaleTool's grip pick
 * when two grips share a pixel. Seen straight down the blue axis, a box's
 * +Z and -Z face grips sit under one pixel; the grip nearest the eye (the
 * one a person sees) wins, not the order of the grip list. Grips that do not
 * share a pixel keep the nearest-on-screen rule.
 */

import { describe, expect, it } from 'vitest'
import * as THREE from 'three'
import { ScaleTool } from './ScaleTool'
import type { Ray } from '../viewport/math'

type Vec3 = [number, number, number]
interface Grip { pos: Vec3; opposite: Vec3; axisIndex: 0 | 1 | 2 | null; axisIndex2: 0 | 1 | 2 | null }

const face = (pos: Vec3, opposite: Vec3, axis: 0 | 1 | 2): Grip => ({ pos, opposite, axisIndex: axis, axisIndex2: null })
const TOP = face([0.5, 0.5, 0.5], [0.5, 0.5, 0], 2)
const BOTTOM = face([0.5, 0.5, 0], [0.5, 0.5, 0.5], 2)

function tool(): { pick: (ray: Ray, grips: Grip[]) => Grip | null } {
  const t = new ScaleTool({} as never, new THREE.Group(), null, [], () => {}, () => {})
  // A parallel view at 1 cm per pixel, as the render loop hands over.
  t.updateGripScale(new THREE.OrthographicCamera(), () => 0.01)
  return { pick: (ray, grips) => (t as unknown as { _pickGrip: (r: Ray, g: Grip[]) => Grip | null })._pickGrip(ray, grips) }
}

const down = (x: number, y: number): Ray => ({ origin: [x, y, 50], direction: [0, 0, -1] })
const up = (x: number, y: number): Ray => ({ origin: [x, y, -50], direction: [0, 0, 1] })

describe('ScaleTool grip pick: grips sharing a pixel', () => {
  it('looking down: the top grip wins, whichever comes first in the list', () => {
    const t = tool()
    expect(t.pick(down(0.5, 0.5), [BOTTOM, TOP])).toBe(TOP)
    expect(t.pick(down(0.5, 0.5), [TOP, BOTTOM])).toBe(TOP)
    expect(t.pick(down(0.52, 0.49), [BOTTOM, TOP])).toBe(TOP)
  })

  it('looking up: the bottom grip wins', () => {
    const t = tool()
    expect(t.pick(up(0.5, 0.5), [TOP, BOTTOM])).toBe(BOTTOM)
  })

  it('grips a few pixels apart on screen keep the nearest-on-screen rule', () => {
    const t = tool()
    const far = face([0.5, 0.55, 0], [0.5, 0.55, 0.5], 2) // 5 px off TOP on screen, behind it
    expect(t.pick(down(0.5, 0.56), [TOP, far])).toBe(far)
  })

  it('nothing within the pick tolerance: no grip', () => {
    const t = tool()
    expect(t.pick(down(2, 2), [TOP, BOTTOM])).toBeNull()
  })
})
