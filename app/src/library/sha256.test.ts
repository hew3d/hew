import { afterEach, describe, expect, it, vi } from 'vitest'
import { sha256Hex } from './itemFiles'

afterEach(() => { vi.unstubAllGlobals() })

describe('sha256Hex without crypto.subtle (a page served over plain http)', () => {
  it('gives the digest the browser gives, at every padding length', async () => {
    const all = Uint8Array.from({ length: 300 }, (_, i) => (i * 31 + 7) & 0xff)
    // Views with an offset too: wasm hands those out.
    const inputs = [...Array(200).keys()].map((n) => all.subarray(n % 5, (n % 5) + n))
    const expected: string[] = []
    for (const b of inputs) expected.push(await sha256Hex(b))
    vi.stubGlobal('crypto', {})
    for (const [i, b] of inputs.entries()) expect(await sha256Hex(b)).toBe(expected[i])
  })

  it('matches the published value for "abc"', async () => {
    vi.stubGlobal('crypto', {})
    expect(await sha256Hex(new TextEncoder().encode('abc'))).toBe(
      'ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad',
    )
  })
})
