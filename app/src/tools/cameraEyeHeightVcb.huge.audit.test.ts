// A typed height too large to hold as a number must not become the eye height.
import { describe, it, expect } from 'vitest'
import { eyeHeightHandleKey } from './cameraEyeHeightVcb'

describe('eye height typed too large to represent', () => {
  it('is not committed', () => {
    const r = eyeHeightHandleKey(`${'9'.repeat(306)}km`, 'Enter', 'm')
    expect(r.committed).toBeNull()
    expect(r.refusal).toBeNull()
    expect(r.blocked?.code).toBe('TypedValueUnused')
  })
})
