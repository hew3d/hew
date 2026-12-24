// @vitest-environment jsdom
/**
 * The Realistic Materials preference (reflective-materials D15, D16): three
 * stored states (on, off, nothing) against three GPU states (hardware,
 * software, unavailable), and the one memoized probe behind them.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { isSoftwareRenderer, type GpuProbeResult } from '../viewport/gpuClassify'

const KEY = 'hew.settings.realisticMaterials'
const OVERRIDE = 'hew.debug.gpuProfile'

const GPU: Record<'hardware' | 'software' | 'unavailable', GpuProbeResult> = {
  hardware: { caveatContextOk: true, rendererString: 'Apple M1' },
  software: { caveatContextOk: true, rendererString: 'llvmpipe (LLVM 15.0.7, 256 bits)' },
  unavailable: { caveatContextOk: false, rendererString: '' },
}

async function fresh() {
  vi.resetModules()
  return import('./view')
}

beforeEach(() => localStorage.clear())
afterEach(() => localStorage.clear())

describe('resolveRealisticMaterials', () => {
  it.each([
    [true, 'hardware', true],
    [true, 'software', true],
    [true, 'unavailable', true],
    [false, 'hardware', false],
    [false, 'software', false],
    [false, 'unavailable', false],
    [null, 'hardware', true],
    [null, 'software', false],
    [null, 'unavailable', false],
  ] as const)('stored %s on %s GPU resolves to %s', async (stored, gpu, expected) => {
    const { resolveRealisticMaterials } = await fresh()
    expect(resolveRealisticMaterials(stored, isSoftwareRenderer(GPU[gpu]))).toBe(expected)
  })
})

describe('the preference', () => {
  it('holds nothing until set, then persists and notifies', async () => {
    const view = await fresh()
    expect(view.getRealisticMaterials()).toBeNull()
    const cb = vi.fn()
    const off = view.subscribeRealisticMaterials(cb)
    view.setRealisticMaterials(false)
    expect(cb).toHaveBeenCalledWith(false)
    expect(localStorage.getItem(KEY)).toBe('false')
    off()
    expect((await fresh()).getRealisticMaterials()).toBe(false)
  })

  it('follows another tab and ignores junk', async () => {
    const view = await fresh()
    window.dispatchEvent(new StorageEvent('storage', { key: KEY, newValue: 'true' }))
    expect(view.getRealisticMaterials()).toBe(true)
    window.dispatchEvent(new StorageEvent('storage', { key: KEY, newValue: 'junk' }))
    expect(view.getRealisticMaterials()).toBe(true)
  })

  it('currentRealisticMaterials follows the probe until something is stored', async () => {
    localStorage.setItem(OVERRIDE, 'software')
    const view = await fresh()
    expect(view.currentRealisticMaterials()).toBe(false)
    view.setRealisticMaterials(true)
    expect(view.currentRealisticMaterials()).toBe(true)
  })
})

describe('sessionRenderProfile', () => {
  it('probes once per window, honoring the debug override', async () => {
    localStorage.setItem(OVERRIDE, 'hardware')
    vi.resetModules()
    const { sessionRenderProfile } = await import('../viewport/gpuCapability')
    const first = sessionRenderProfile()
    expect(first.software).toBe(false)
    localStorage.setItem(OVERRIDE, 'software')
    expect(sessionRenderProfile()).toBe(first)
  })
})
