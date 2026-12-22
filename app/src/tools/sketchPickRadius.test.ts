import { describe, expect, it } from 'vitest'
import { setPickAperture, sketchPickRadius, SKETCH_PICK_PX } from './pickPolicy'

describe('sketchPickRadius', () => {
  it('is undefined under perspective (the kernel keeps its angular cone)', () => {
    setPickAperture({ kind: 'perspective', fovYDeg: 45 }, 720)
    expect(sketchPickRadius()).toBeUndefined()
  })

  it('is pick pixels times world-per-pixel under parallel projection', () => {
    setPickAperture({ kind: 'parallel', worldPerPixel: 0.01 }, 720)
    expect(sketchPickRadius()).toBeCloseTo(SKETCH_PICK_PX * 0.01, 12)
  })

  it('scales with zoom', () => {
    setPickAperture({ kind: 'parallel', worldPerPixel: 0.01 }, 720)
    const far = sketchPickRadius() as number
    setPickAperture({ kind: 'parallel', worldPerPixel: 0.00125 }, 720)
    expect(sketchPickRadius() as number).toBeCloseTo(far / 8, 12)
  })

  it('is undefined for a degenerate parallel pixel size (kernel default)', () => {
    setPickAperture({ kind: 'parallel', worldPerPixel: 0 }, 720)
    expect(sketchPickRadius()).toBeUndefined()
  })
})
