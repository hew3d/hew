/**
 * applyDimensionCarry: a carried dimension the kernel refuses stays where it
 * was, and the rest of the carry still lands (#98).
 */
import { describe, it, expect, vi } from 'vitest'
import { applyDimensionCarry, type CarriedDimension } from './carryDimensions'
import type { Scene as WasmScene } from '../wasm/loader'

const TRANSLATE_X_5 = new Float64Array([1, 0, 0, 5, 0, 1, 0, 0, 0, 0, 1, 0])

const dim = (id: bigint): CarriedDimension => ({
  id,
  a: [0, 0, 0],
  b: [2, 0, 0],
  offset: [0, -1, 0],
  plane: [0, 0, 0, 0, 0, 1],
  textOverride: undefined,
})

function sceneRefusing(refusedId: bigint) {
  const updated: bigint[] = []
  const update = vi.fn((id: bigint) => {
    if (id === refusedId) {
      throw new Error('DegenerateAnnotation: annotation geometry is degenerate')
    }
    updated.push(id)
  })
  const scene = { update_linear_dimension: update } as unknown as WasmScene
  return { scene, update, updated }
}

describe('applyDimensionCarry', () => {
  it('leaves a dimension the kernel refuses in place and still carries the others', () => {
    const { scene, update, updated } = sceneRefusing(78n)
    expect(() =>
      applyDimensionCarry(scene, [dim(77n), dim(78n), dim(79n)], TRANSLATE_X_5),
    ).not.toThrow()
    // Every carried dimension was attempted, in order.
    expect(update.mock.calls.map((c) => c[0])).toEqual([77n, 78n, 79n])
    // The refused one is not re-issued; the other two are.
    expect(updated).toEqual([77n, 79n])
  })

  it('does not rethrow when the only carried dimension is refused', () => {
    const { scene, updated } = sceneRefusing(77n)
    expect(() => applyDimensionCarry(scene, [dim(77n)], TRANSLATE_X_5)).not.toThrow()
    expect(updated).toEqual([])
  })

  it('rethrows a failure that is not a degenerate dimension', () => {
    const scene = {
      update_linear_dimension: vi.fn(() => {
        throw new Error('UnknownObject: no such object')
      }),
    } as unknown as WasmScene
    expect(() => applyDimensionCarry(scene, [dim(77n)], TRANSLATE_X_5)).toThrow(/UnknownObject/)
  })

  it('does nothing for an empty carry', () => {
    const { scene, update } = sceneRefusing(77n)
    applyDimensionCarry(scene, [], TRANSLATE_X_5)
    expect(update).not.toHaveBeenCalled()
  })
})
