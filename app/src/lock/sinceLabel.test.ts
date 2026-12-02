import { describe, expect, it } from 'vitest'
import { needsHewFrom, sinceLabel } from './sinceLabel'

describe('needsHewFrom', () => {
  it('keeps a pre-release suffix', () => {
    expect(needsHewFrom('node is locked (needs Hew 1.6.0-rc1)')).toBe('1.6.0-rc1')
    expect(needsHewFrom('needs Hew 1.6.0-beta.2.')).toBe('1.6.0-beta.2')
  })
  it('reads a plain release and none', () => {
    expect(needsHewFrom('needs Hew 1.6.0)')).toBe('1.6.0')
    expect(needsHewFrom('nothing here')).toBeNull()
  })
  it('the label stays major.minor', () => {
    expect(sinceLabel('1.6.0-rc1')).toBe('1.6')
  })
})
