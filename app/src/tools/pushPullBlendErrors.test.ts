import { describe, expect, it } from 'vitest'
import { BLEND_ERRORS } from '../kernelErrorCopy/blend'
import { PUSH_PULL_BLEND_ROWS, pushPullBlendMessage } from './pushPullBlendErrors'

const FIT_AFTER_MOVE = "The fillet here doesn't fit after that move. Try a shorter distance."
const OBSTRUCTED = 'After that move, the fillet here would cut into other geometry. Try a shorter distance.'
const UNSUPPORTED_EDGE = "Push/Pull can't resize this fillet shape. Change it with the Fillet tool."
const REBUILD = "The fillet here can't be rebuilt after that move."

/** Codes whose Push/Pull text is the Fillet tool's own existing copy. */
const FALL_THROUGH = ['BlendModified', 'DependentBlend', 'UnknownBlend', 'NonUniformInstance', 'BlendFacesFlush']

describe('pushPullBlendMessage — the fillet copy Push/Pull shows', () => {
  it.each(['RadiusTooLarge', 'ProfileTooWide', 'CornerRadiusTooLarge'])(
    '%s says the fillet does not fit after the move',
    (code) => {
      expect(pushPullBlendMessage(code)).toBe(FIT_AFTER_MOVE)
    },
  )

  it('Obstructed says the fillet would cut into other geometry', () => {
    expect(pushPullBlendMessage('Obstructed')).toBe(OBSTRUCTED)
  })

  it('UnsupportedEdge says Push/Pull cannot resize the shape', () => {
    expect(pushPullBlendMessage('UnsupportedEdge')).toBe(UNSUPPORTED_EDGE)
  })

  it.each(FALL_THROUGH)('%s falls through to the kernel copy', (code) => {
    expect(pushPullBlendMessage(code)).toBeNull()
  })

  it('a blend code without its own row gets the rebuild sentence', () => {
    expect(pushPullBlendMessage('BlendDegenerate')).toBe(REBUILD)
    expect(pushPullBlendMessage('CornerNotBlendable')).toBe(REBUILD)
    expect(pushPullBlendMessage('BadSpec')).toBe(REBUILD)
  })

  it('a code outside the blend family is not handled here', () => {
    expect(pushPullBlendMessage('ThicknessTooSmall')).toBeNull()
    expect(pushPullBlendMessage('ProfileTooWideForCorner')).toBeNull()
    expect(pushPullBlendMessage('')).toBeNull()
  })
})

describe('PUSH_PULL_BLEND_ROWS — every explicit row is a real blend code', () => {
  it.each([...PUSH_PULL_BLEND_ROWS.keys()])('%s is a code in BLEND_ERRORS', (code) => {
    expect(Object.prototype.hasOwnProperty.call(BLEND_ERRORS, code)).toBe(true)
  })
})

describe('pushPullBlendMessage — every blend code has a Push/Pull answer', () => {
  const blendCodes = Object.keys(BLEND_ERRORS)

  it('lists the blend codes from the Fillet copy table', () => {
    expect(blendCodes.length).toBeGreaterThan(0)
  })

  it.each(blendCodes)('%s has a row or falls to the default rebuild sentence', (code) => {
    const text = pushPullBlendMessage(code)
    const hasRow = [FIT_AFTER_MOVE, OBSTRUCTED, UNSUPPORTED_EDGE].includes(text ?? '')
    const isFallThrough = FALL_THROUGH.includes(code)
    if (isFallThrough) {
      expect(text).toBeNull()
    } else {
      // Either its own row, or the default. A new blend code that lands on the
      // default is allowed by design; the explicit list above pins the rest.
      expect(hasRow || text === REBUILD).toBe(true)
    }
  })
})
