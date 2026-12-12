/**
 * The part card's size is shown only when the kernel can give a frame. The
 * kernel's "nothing to measure" answers (NotPlaced, NoPartFrame) and the
 * over-expansion answer (TooManyOccurrences) leave the card showing the name
 * alone; any other kernel error is a real failure and must reach the caller.
 * A small fake scene stands in for the kernel: no model is built here.
 */
import { describe, expect, it } from 'vitest'
import { loadErrorKind, partCard } from './inspect'
import type { ViewerSelection } from './context'
import type { ViewerSessionScene } from './kernel'

const fallbackName = (): string => 'Part'

/** A scene whose part-frame reads throw `message`, with one named object. */
function sceneThrowing(message: string): ViewerSessionScene {
  const fail = (): never => {
    throw new Error(message)
  }
  return {
    object_name: () => 'Cabinet',
    group_name: () => undefined,
    instance_name: () => undefined,
    instance_def: () => undefined,
    component_name: () => undefined,
    top_level_nodes: () => [],
    group_members: () => [],
    part_frame_json: fail,
    member_part_frame_json: fail,
  } as unknown as ViewerSessionScene
}

const objectSelection: ViewerSelection = { kind: 'node', node: { kind: 'object', id: 7 } } as unknown as ViewerSelection
const memberSelection: ViewerSelection = { kind: 'member', instance: 3n, object: 7n }

describe('partCard over kernel errors', () => {
  it.each([
    ['NotPlaced', objectSelection],
    ['NoPartFrame', objectSelection],
    ['TooManyOccurrences', objectSelection],
    ['NotPlaced', memberSelection],
    ['NoPartFrame', memberSelection],
    ['TooManyOccurrences', memberSelection],
  ])('shows the name alone when the kernel says %s', (code, selection) => {
    const scene = sceneThrowing(`${code}: some detail the card does not show`)
    expect(partCard(scene, selection, fallbackName)).toEqual({ name: 'Cabinet', size: null })
  })

  it('throws any other kernel error', () => {
    const scene = sceneThrowing('Corrupt: the frame is damaged')
    expect(() => partCard(scene, objectSelection, fallbackName)).toThrow('Corrupt: the frame is damaged')
    expect(() => partCard(scene, memberSelection, fallbackName)).toThrow('Corrupt: the frame is damaged')
  })
})

describe('loadErrorKind over the nesting bounds', () => {
  it.each(['TooManyPlacements', 'NestingTooDeep'])('classes %s as too large', (code) => {
    expect(loadErrorKind(new Error(`${code}: detail the viewer does not show`))).toBe('too-large')
  })
})
