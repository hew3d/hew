import { afterEach, describe, expect, it, vi } from 'vitest'

vi.mock('../i18n/format', async (original) => ({
  ...(await original<typeof import('../i18n/format')>()),
  intlLocale: () => 'de',
}))

import { formatLength, setLengthUnit } from '../settings/units'
import { displayedLength } from './displayedValue'

afterEach(() => setLengthUnit('m'))

describe('displayedLength where the decimal separator is a comma', () => {
  it('is the value the box reads', () => {
    setLengthUnit('mm')
    expect(formatLength(0.00512345)).toBe('~5,1 mm')
    expect(displayedLength(0.00512345)).toBeCloseTo(0.0051, 12)
  })
})
