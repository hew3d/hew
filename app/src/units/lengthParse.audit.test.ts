/**
 * Length entry audit oracle (area E).
 */
import { describe, expect, it } from 'vitest'
import { parseLengthToMeters } from '../settings/units'

describe('a length too large to be a number', () => {
  // E23
  // Held: the plugin boot script bundles this parser, so a fix has to
  // regenerate the committed boot artifacts.
  it.fails('does not parse, with or without a unit suffix', () => {
    for (const text of [`${'1'.repeat(307)}km`, '9'.repeat(400)]) {
      const got = parseLengthToMeters(text)
      expect(got === null || Number.isFinite(got), String(got)).toBe(true)
    }
  })
})
