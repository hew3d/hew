import { describe, expect, it } from 'vitest'
import { parseSoftenDegrees } from './smoothActions'

describe('Soften edges under', () => {
  // H18
  it('reads an angle typed with a comma decimal', () => {
    expect(parseSoftenDegrees('12,5')).toBe(12.5)
  })
})
