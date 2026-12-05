// @vitest-environment jsdom
/**
 * The Units setting as the plugin host reads it (`hostUnits.ts`): what a
 * realm is told, and every change that tells it again: the format and the
 * precision (this window's, the socket's `hew.view.units`, which sets the
 * same setting, and another window's) and the language. And that
 * `startPluginHost` hands it to the host.
 */

import { i18n } from '@lingui/core'
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'
import { requiresPreview } from '../test/requiresPreview'
import { DEFAULT_PRECISION, setLengthUnit, setPrecision } from '../settings/units'
import type { HostEnv } from './hostCore'
import { hostUnits } from './hostUnits'

const built = vi.hoisted(() => ({ env: null as unknown }))

vi.mock('./hostCore', () => ({
  createPluginHost: (env: unknown) => {
    built.env = env
    return {
      sync: async () => {},
      dispose: () => {},
      dispatch: async () => undefined,
      states: () => ({}),
      reasons: () => ({}),
      listening: () => [],
      noteUserActivation: () => {},
    }
  },
}))

/** What `hostUnits()` answers: the two members of the host's environment
 *  that carry the units. */
type Seam = Required<Pick<HostEnv, 'units' | 'onUnitsChange'>>

describe("the host's view of the Units setting", () => {
  let units: Seam
  let heard: ReturnType<typeof vi.fn<() => void>>
  let off: () => void
  beforeEach((ctx) => {
    requiresPreview(ctx, 'plugins')
    setLengthUnit('m')
    units = hostUnits()
    heard = vi.fn<() => void>()
    off = units.onUnitsChange(heard)
  })
  afterEach(() => {
    off?.()
    for (const f of ['m', 'cm', 'mm', 'dec_in', 'frac_in', 'arch'] as const) setPrecision(DEFAULT_PRECISION[f], f)
    setLengthUnit('m')
    i18n.activate('en')
  })

  it("is the format, that format's precision and the locale numbers are written in", () => {
    expect(units.units()).toEqual({ format: 'm', precision: 3, locale: 'en' })
    setPrecision(8, 'arch')
    setLengthUnit('arch')
    expect(units.units()).toEqual({ format: 'arch', precision: 8, locale: 'en' })
  })

  it('tells of a change of format and of precision', () => {
    setLengthUnit('mm')
    expect(heard).toHaveBeenCalled()
    expect(units.units().format).toBe('mm')
    heard.mockClear()
    setPrecision(4)
    expect(heard).toHaveBeenCalled()
    expect(units.units().precision).toBe(4)
  })

  it('tells of a change made in another window', () => {
    window.dispatchEvent(new StorageEvent('storage', { key: 'hew.settings.lengthUnit', newValue: 'cm' }))
    expect(heard).toHaveBeenCalled()
    expect(units.units().format).toBe('cm')
    heard.mockClear()
    window.dispatchEvent(
      new StorageEvent('storage', { key: 'hew.settings.precision', newValue: JSON.stringify({ ...DEFAULT_PRECISION, cm: 5 }) }),
    )
    expect(heard).toHaveBeenCalled()
    expect(units.units().precision).toBe(5)
  })

  it('tells of a language change, and names the locale as numbers are formatted in it', () => {
    for (const [language, locale] of [
      ['de', 'de'],
      ['ar', 'ar-u-nu-latn'],
      ['pseudo-LOCALE', 'en'],
      ['en', 'en'],
    ]) {
      if (language !== 'en') i18n.load(language, {})
      heard.mockClear()
      i18n.activate(language)
      expect(heard, language).toHaveBeenCalled()
      expect(units.units().locale, language).toBe(locale)
    }
  })

  it('tells nothing after the subscription ends', () => {
    off()
    setLengthUnit('mm')
    i18n.load('de', {})
    i18n.activate('de')
    expect(heard).not.toHaveBeenCalled()
  })
})

describe('startPluginHost and the units', () => {
  let startPluginHost: typeof import('./host').startPluginHost
  // The host module pulls in the kernel module and the React pieces it
  // mounts: loaded once, with room for a busy machine.
  beforeAll(async () => {
    ;({ startPluginHost } = await import('./host'))
  }, 60_000)
  beforeEach((ctx) => requiresPreview(ctx, 'plugins'))
  afterEach(() => setLengthUnit('m'))

  for (const platform of [undefined, 'shop'] as const) {
    it(`gives the host the Units setting${platform === 'shop' ? ' in Shop' : ''}`, () => {
      const stop = startPluginHost({
        bridge: { getScene: () => null, getViewportApi: () => null, reconcile: vi.fn() },
        toast: () => {},
        harness: null,
        ...(platform === undefined ? {} : { platform }),
      })
      try {
        const env = built.env as HostEnv
        const heard = vi.fn<() => void>()
        const off = env.onUnitsChange?.(heard)
        setLengthUnit('frac_in')
        expect(env.units?.()).toEqual({ format: 'frac_in', precision: 16, locale: 'en' })
        expect(heard).toHaveBeenCalled()
        off?.()
      } finally {
        stop()
      }
    })
  }
})
