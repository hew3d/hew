/**
 * The one measurement type and the blocked codes
 * (docs/design/lost-actions.md D32, D33). The type assertions are checked by
 * `tsc --noEmit`.
 */
import { describe, expect, expectTypeOf, it } from 'vitest'
import { APP_ERROR_CODES } from '../test/sourceScan'
import type { BlockedEntry, BlockedEntryCode, OnMeasurement } from './types'

describe('the measurement types', () => {
  it('OnMeasurement takes text and optional frozen / blocked', () => {
    expectTypeOf<OnMeasurement>().toEqualTypeOf<
      (text: string, opts?: { frozen?: boolean; blocked?: BlockedEntry }) => void
    >()
    expectTypeOf<BlockedEntry>().toEqualTypeOf<{ code: BlockedEntryCode; reason: string }>()
    expectTypeOf<BlockedEntryCode>().toEqualTypeOf<'RetypeEnded' | 'TypedZeroDistance' | 'TypedValueUnused' | 'NonUniformInstance' | 'NotInPlane' | 'PointOffPlane' | 'PlaneMissesSolid' | 'SliceBlocked'>()
  })

  it('the codes are app error codes', () => {
    for (const code of ['RetypeEnded', 'TypedZeroDistance', 'TypedValueUnused', 'NotInPlane']) {
      expect(APP_ERROR_CODES as readonly string[]).toContain(code)
    }
  })
})
