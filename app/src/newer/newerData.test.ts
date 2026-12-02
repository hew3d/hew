import { describe, expect, it } from 'vitest'
import {
  leftoverBodyText,
  leftoverLines,
  newerBarFor,
  newerBarReadonlyText,
  newerBarText,
  newerWarningText,
  parseNewerData,
  readNewerData,
} from './newerData'

const REPORT = JSON.stringify({
  features: [
    { name: 'future-a', since: '1.6.0', rule: 'tied', approx: false, owners: 2 },
    { name: 'future-b', since: '9.9.0', rule: 'readonly', approx: true, owners: 3 },
    { name: null, since: null, rule: 'keep', approx: false, owners: 1 },
  ],
  leftovers: [
    { feature: 'future-a', labelKey: 'k', ownerSid: '7' },
    { feature: 'future-a', labelKey: 'k', ownerSid: null },
    { feature: 'future-b', labelKey: 'k', ownerSid: '8' },
  ],
  touched: 1,
  readonlyOwners: 2,
})

describe('newer data', () => {
  it('parses the kernel report', () => {
    const r = parseNewerData(REPORT)
    expect(r.features).toHaveLength(3)
    expect(r.features[2]).toMatchObject({ name: null, since: null, rule: 'keep' })
    expect(r.touched).toBe(1)
    expect(r.leftovers[1]).toEqual({ feature: 'future-a', labelKey: 'k', ownerSid: null })
  })

  it('reads nothing from malformed text or a kernel without the call', () => {
    expect(parseNewerData('nope').features).toEqual([])
    expect(readNewerData({}).features).toEqual([])
    expect(readNewerData({ newer_data_json: () => { throw new Error('x') } }).touched).toBe(0)
  })

  it('the bar names the highest release as major.minor, the read-only count and approximation', () => {
    const bar = newerBarFor(parseNewerData(REPORT))
    expect(bar).not.toBeNull()
    expect(newerBarText(bar!)).toBe('This file has features from a newer Hew (9.9). What this version doesn’t understand is kept as it is when you save.')
    expect(newerBarReadonlyText(bar!)).toBe('2 items need Hew 9.9 to edit')
    expect(bar!.approx).toBe(true)
  })

  it('with no known release the bar says "a newer Hew" and has no read-only line', () => {
    const bar = newerBarFor(parseNewerData(JSON.stringify({ features: [{ name: null, since: null, rule: 'keep', approx: false, owners: 1 }], leftovers: [], touched: 0 })))!
    expect(newerBarText(bar)).toBe('This file has features from a newer Hew. What this version doesn’t understand is kept as it is when you save.')
    expect(newerBarReadonlyText(bar)).toBeNull()
    expect(bar.approx).toBe(false)
  })

  it('takes the distinct read-only owner count from the report, not a sum of feature counts', () => {
    const report = JSON.stringify({
      features: [
        { name: 'a', since: '1.6.0', rule: 'readonly', approx: false, owners: 1 },
        { name: 'b', since: '1.6.0', rule: 'readonly', approx: false, owners: 1 },
      ],
      leftovers: [],
      touched: 0,
      readonlyOwners: 1,
    })
    expect(newerBarFor(parseNewerData(report))!.readonlyOwners).toBe(1)
  })

  it('no bar for a file that carries nothing', () => {
    expect(newerBarFor(parseNewerData(JSON.stringify({ features: [], leftovers: [], touched: 0 })))).toBeNull()
  })

  it('the warning names the newest release among the features an edit loses', () => {
    expect(newerWarningText(parseNewerData(REPORT))).toBe(
      'This item has features from Hew 1.6 that this version can’t update. Saving removes them from the items you changed. Undo keeps them.',
    )
  })

  it('the leftover dialog counts items and groups lines by feature', () => {
    const r = parseNewerData(REPORT)
    expect(leftoverBodyText(r.leftovers.length)).toBe('3 items in this file no longer match the model:')
    expect(leftoverLines(r.leftovers)).toEqual([
      { feature: 'future-a', count: 2 },
      { feature: 'future-b', count: 1 },
    ])
  })
})
