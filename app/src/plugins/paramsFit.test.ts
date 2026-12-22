import { describe, expect, it } from 'vitest'
import { paramsFit } from './paramsFit'

const one = (v: unknown) => ({ type: 'object', properties: { v }, required: ['v'], additionalProperties: false })

describe('params against a declared schema', () => {
  it.each<[string, unknown, unknown, boolean]>([
    ['integer written as 2.0', { type: 'integer' }, 2.0, true],
    ['fraction for an integer', { type: 'integer' }, 2.5, false],
    ['either of two types', { type: ['string', 'null'] }, null, true],
    ['array for an object', { type: 'object' }, [], false],
    ['enum member', { enum: [{ a: 1, b: 2 }] }, { b: 2, a: 1 }, true],
    ['not in the enum', { enum: ['a'] }, 'b', false],
    ['other than the const', { const: 1 }, 2, false],
    ['below the minimum', { minimum: 2 }, 1, false],
    ['above the maximum', { maximum: 2 }, 3, false],
    ['two code points', { maxLength: 2 }, '\u{1F600}\u{1F600}', true],
    ['too short', { minLength: 2 }, 'a', false],
    ['too many items', { maxItems: 1 }, [1, 2], false],
    ['an item of the wrong type', { items: { type: 'string' } }, [1], false],
    ['an extra member of the wrong type', { additionalProperties: { type: 'string' } }, { x: 1 }, false],
    ['one of one', { oneOf: [{ type: 'string' }, { type: 'number' }] }, 1, true],
    ['one of two', { oneOf: [{ type: 'number' }, { type: 'integer' }] }, 1, false],
    ['any of none', { anyOf: [{ type: 'string' }] }, 1, false],
  ])('%s', (_what, schema, value, fits) => {
    expect(paramsFit(one(schema), { v: value })).toBe(fits)
  })

  it('takes no property the schema does not name, and wants every required one', () => {
    expect(paramsFit(one({}), {})).toBe(false)
    expect(paramsFit(one({}), { v: 1, w: 1 })).toBe(false)
    expect(paramsFit({ type: 'object', properties: {}, additionalProperties: false }, {})).toBe(true)
  })
})
