// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { i18n } from '@lingui/core'
import {
  effectiveDecimalMark,
  getDecimalMarkSetting,
  setDecimalMarkSetting,
  subscribeDecimalMarkSetting,
  subscribeEffectiveDecimalMark,
  type DecimalMarkSetting,
} from './decimalMark'

const KEY = 'hew.settings.decimalMark'

/** Catalog contents do not matter here, only which locale is active. */
const language = (locale: string) => {
  if (locale !== 'en') i18n.load(locale, {})
  i18n.activate(locale)
}

const fresh = async () => {
  vi.resetModules()
  return import('./decimalMark')
}

const fromOtherTab = (newValue: string) => window.dispatchEvent(new StorageEvent('storage', { key: KEY, newValue }))

const offs: (() => void)[] = []

beforeEach(() => {
  language('en')
  localStorage.clear()
})

afterEach(() => {
  for (const off of offs.splice(0)) off()
  try {
    setDecimalMarkSetting('auto')
  } finally {
    language('en')
    localStorage.clear()
  }
})

describe('the setting', () => {
  it('defaults to Automatic', async () => {
    const m = await fresh()
    expect(m.getDecimalMarkSetting()).toBe('auto')
  })

  it.each<DecimalMarkSetting>(['auto', 'period', 'comma'])('persists and restores %s', async (value) => {
    setDecimalMarkSetting(value)
    expect(getDecimalMarkSetting()).toBe(value)
    expect(localStorage.getItem(KEY)).toBe(value)
    expect((await fresh()).getDecimalMarkSetting()).toBe(value)
  })

  it('ignores garbage in storage', async () => {
    localStorage.setItem(KEY, 'dot')
    expect((await fresh()).getDecimalMarkSetting()).toBe('auto')
  })

  it('tells its subscribers', () => {
    setDecimalMarkSetting('auto')
    const seen: DecimalMarkSetting[] = []
    const off = subscribeDecimalMarkSetting((v) => seen.push(v))
    offs.push(off)
    setDecimalMarkSetting('comma')
    off()
    setDecimalMarkSetting('period')
    expect(seen).toEqual(['comma'])
  })
})

describe('effectiveDecimalMark', () => {
  it.each([['en', '.'], ['de', ','], ['ar', '.'], ['ru', ','], ['ja', '.'], ['pseudo-LOCALE', '.']])(
    'Automatic under %s is "%s"',
    (locale, mark) => {
      setDecimalMarkSetting('auto')
      language(locale)
      expect(effectiveDecimalMark()).toBe(mark)
    },
  )

  it.each(['en', 'de', 'ar', 'ru', 'ja'])('an explicit choice wins over %s', (locale) => {
    language(locale)
    setDecimalMarkSetting('period')
    expect(effectiveDecimalMark()).toBe('.')
    setDecimalMarkSetting('comma')
    expect(effectiveDecimalMark()).toBe(',')
  })
})

describe('subscribeEffectiveDecimalMark', () => {
  const watch = () => {
    const seen: string[] = []
    offs.push(subscribeEffectiveDecimalMark((m) => seen.push(m)))
    return seen
  }

  it('fires when a setting change moves the mark, and not otherwise', () => {
    setDecimalMarkSetting('auto')
    const seen = watch()
    setDecimalMarkSetting('period') // still "."
    expect(seen).toEqual([])
    setDecimalMarkSetting('comma')
    setDecimalMarkSetting('auto') // back to en
    expect(seen).toEqual([',', '.'])
  })

  it('fires when the language moves the mark under Automatic', () => {
    setDecimalMarkSetting('auto')
    const seen = watch()
    language('ja') // still "."
    expect(seen).toEqual([])
    language('de')
    language('ru') // still ","
    language('en')
    expect(seen).toEqual([',', '.'])
  })

  it('ignores the language under an explicit choice', () => {
    setDecimalMarkSetting('period')
    const seen = watch()
    language('de')
    expect(seen).toEqual([])
  })

  it('stops after unsubscribing', () => {
    setDecimalMarkSetting('auto')
    const seen: string[] = []
    const off = subscribeEffectiveDecimalMark((m) => seen.push(m))
    off()
    setDecimalMarkSetting('comma')
    language('de')
    expect(seen).toEqual([])
  })
})

describe('another window', () => {
  afterEach(() => {
    // @ts-expect-error -- jsdom has no such property unless a test set it.
    delete window.__TAURI_INTERNALS__
  })

  it('syncs from another tab through the storage event and ignores garbage', () => {
    setDecimalMarkSetting('auto')
    const seen: string[] = []
    offs.push(subscribeEffectiveDecimalMark((m) => seen.push(m)))
    fromOtherTab('comma')
    expect(getDecimalMarkSetting()).toBe('comma')
    fromOtherTab('junk')
    expect(getDecimalMarkSetting()).toBe('comma')
    expect(seen).toEqual([','])
  })

  it('applies a settings-changed event from its own payload key (desktop shell)', async () => {
    const callbacks: ((e: { payload: unknown }) => void)[] = []
    Object.defineProperty(window, '__TAURI_INTERNALS__', {
      value: {
        transformCallback: (cb: (e: { payload: unknown }) => void) => callbacks.push(cb),
        invoke: async () => 0,
        unregisterCallback: () => {},
      },
      configurable: true,
    })
    const m = await fresh()
    await vi.waitFor(() => expect(callbacks.length).toBeGreaterThan(0))
    const send = (payload: unknown) => callbacks.forEach((cb) => cb({ payload }))
    send({ decimalMark: 'comma' })
    expect(m.getDecimalMarkSetting()).toBe('comma')
    send({ lengthUnit: 'cm' })
    send({ decimalMark: 'junk' })
    expect(m.getDecimalMarkSetting()).toBe('comma')
  })
})
