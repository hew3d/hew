import { describe, expect, it } from 'vitest'
import { resolveBuildStamp } from './buildVersion'

describe('resolveBuildStamp', () => {
  it('keeps the plain version when the sha is absent, empty or whitespace', () => {
    for (const sha of [undefined, '', '   ', '\t\n']) {
      expect(resolveBuildStamp('1.3.1', sha)).toEqual({ version: '1.3.1', beta: false })
    }
  })

  it('sets the beta flag without changing the version string when the sha is present', () => {
    expect(resolveBuildStamp('1.3.1', '18eb47ad')).toEqual({
      version: '1.3.1',
      beta: true,
    })
  })

  it('trims the sha', () => {
    expect(resolveBuildStamp('1.3.1', '  deadbeef\n')).toEqual({ version: '1.3.1', beta: true })
  })

  it('accepts hyphens and mixed case', () => {
    expect(resolveBuildStamp('1.3.1', 'Ab-9')).toEqual({ version: '1.3.1', beta: true })
  })

  it('throws on characters outside [0-9A-Za-z-], dots included', () => {
    for (const sha of ['dead.beef', 'dead beef', 'dead+beef', 'dead_beef', 'dead/beef', 'été']) {
      expect(() => resolveBuildStamp('1.3.1', sha)).toThrow(/HEW_BETA_SHA/)
    }
  })

  it('takes the release version over package.json when one is stamped', () => {
    expect(resolveBuildStamp('1.4.0', undefined, '1.5.0-pre.2')).toEqual({
      version: '1.5.0-pre.2',
      beta: false,
    })
    expect(resolveBuildStamp('1.4.0', 'ab12', '1.5.0')).toEqual({ version: '1.5.0', beta: true })
  })

  it('ignores an empty release stamp and rejects a malformed one', () => {
    for (const v of [undefined, '', '  ']) {
      expect(resolveBuildStamp('1.4.0', undefined, v).version).toBe('1.4.0')
    }
    for (const v of [
      'v1.5.0',
      '1.5',
      '1.5.0+x',
      'latest',
      '01.5.0',
      '1.05.0-pre.1',
      // A core number past u64 is refused here, as the Rust side and the
      // release tag guard refuse it (release.yml, "Parse and guard the tag").
      '99999999999999999999.0.0',
      '1.18446744073709551616.0',
    ]) {
      expect(() => resolveBuildStamp('1.4.0', undefined, v)).toThrow(/HEW_RELEASE_VERSION/)
    }
    expect(resolveBuildStamp('1.4.0', undefined, '18446744073709551615.0.0').version).toBe(
      '18446744073709551615.0.0',
    )
  })

  it('takes a derived version over package.json, and the release version over both', () => {
    expect(resolveBuildStamp('1.4.0', undefined, undefined, '1.6.0-dev.29.gf21768dd').version).toBe(
      '1.6.0-dev.29.gf21768dd',
    )
    expect(resolveBuildStamp('1.4.0', undefined, '  ', '1.6.0-pre.4.dev.1.gf21768dd').version).toBe(
      '1.6.0-pre.4.dev.1.gf21768dd',
    )
    expect(resolveBuildStamp('1.4.0', undefined, '1.5.0-pre.2', '1.6.0-dev.29.gf21768dd').version).toBe(
      '1.5.0-pre.2',
    )
    expect(resolveBuildStamp('1.4.0', undefined, undefined, '').version).toBe('1.4.0')
    expect(resolveBuildStamp('1.4.0', undefined, undefined, '  ').version).toBe('1.4.0')
  })

  it('accepts the four derived forms and rejects anything else', () => {
    for (const v of [
      '1.6.0',
      '1.6.0-dev.29.gf21768dd',
      '1.6.0-pre.4',
      '1.6.0-pre.4.dev.1.gf21768dd',
      '1.5.0-pre.plugin-m2.dev.7.gaaaaaaaa',
    ]) {
      expect(resolveBuildStamp('1.4.0', undefined, undefined, v).version).toBe(v)
    }
    for (const v of [
      'v1.6.0-dev.29.gf21768dd',
      '1.6.0-dev.29',
      '1.6.0-dev.0.gf21768dd',
      '1.6.0-pre.04',
      '1.6.0-dev.29.gabc',
      '1.6.0+beta.deadbeef',
      '1.6.0-pre.4.dev.0.gf21768dd',
      '1.6.0-pre.a.b',
      'garbage',
    ]) {
      expect(() => resolveBuildStamp('1.4.0', undefined, undefined, v)).toThrow(/HEW_DERIVED_VERSION/)
    }
  })
})
