// @vitest-environment jsdom
/**
 * `startPluginHost` and Hew's language (M5 D33, D39). `env.locale()` is the
 * app's active Lingui locale in the editor and in Shop Mode (today it reads
 * `document.documentElement.lang`, then `navigator.language`), and
 * `env.onLocaleChange` tells the host when it changes: fed by the
 * language setting (`subscribeLanguage` in `i18n/activate.ts`) and by the
 * activation that follows it, so the host reads the new locale when it is
 * told.
 *
 * The Settings window has no host of its own: its plugin names come from
 * `displayName` (English-only chrome).
 */

import { i18n } from '@lingui/core'
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'
import { requiresPreview } from '../test/requiresPreview'
import { setLanguageSetting, SYSTEM_LANGUAGE } from '../i18n/language'
import type { HostEnv } from './hostCore'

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

describe('startPluginHost and the language', () => {
  let startPluginHost: typeof import('./host').startPluginHost
  beforeAll(async () => {
    ;({ startPluginHost } = await import('./host'))
  }, 60_000)
  beforeEach((ctx) => {
    requiresPreview(ctx, 'plugins')
    // Two sources the old code read, set to something the app is not in.
    document.documentElement.lang = 'fr'
  })
  afterEach(() => {
    document.documentElement.lang = ''
    i18n.activate('en')
    setLanguageSetting(SYSTEM_LANGUAGE)
  })

  for (const platform of [undefined, 'shop'] as const) {
    const where = platform === 'shop' ? 'Shop' : 'the editor'

    it(`reads the active Lingui locale in ${where}, not the page's lang attribute`, () => {
      const stop = startPluginHost({
        bridge: { getScene: () => null, getViewportApi: () => null, reconcile: vi.fn() },
        toast: () => {},
        harness: null,
        ...(platform === undefined ? {} : { platform }),
      })
      try {
        const env = built.env as HostEnv
        expect(env.locale()).toBe('en')
        i18n.load('de', {})
        i18n.activate('de')
        expect(env.locale()).toBe('de')
      } finally {
        stop()
      }
    })

    it(`tells the host of a language change in ${where}, once the new locale is active`, () => {
      const stop = startPluginHost({
        bridge: { getScene: () => null, getViewportApi: () => null, reconcile: vi.fn() },
        toast: () => {},
        harness: null,
        ...(platform === undefined ? {} : { platform }),
      })
      try {
        const env = built.env as HostEnv & { onLocaleChange(listener: () => void): () => void }
        const seen: string[] = []
        const off = env.onLocaleChange(() => seen.push(env.locale()))
        // What the app does: the setting changes, and the activation follows.
        setLanguageSetting('de')
        i18n.load('de', {})
        i18n.activate('de')
        expect(seen.length).toBeGreaterThan(0)
        expect(seen.at(-1)).toBe('de')
        off()
        seen.length = 0
        i18n.load('ja', {})
        i18n.activate('ja')
        setLanguageSetting('ja')
        expect(seen).toEqual([])
      } finally {
        stop()
      }
    })
  }
})
