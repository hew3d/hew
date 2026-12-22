/* oxlint-disable lingui/no-unlocalized-strings -- test fixtures for Settings > Plugins. */
/**
 * A stand-in installer for the tests of the slim Settings > Plugins content,
 * in both Settings surfaces. Imports no test runner, so it type-checks as app
 * code. `calls` records what was asked of it, in order.
 */

import { i18n } from '@lingui/core'
import { CHECK_SOURCES_LABEL } from '../settings/checkSources'
import type { Listed, PluginInstaller } from './types'

export const INTRO = /runs in a sandbox, and can do only what you allowed/
export const CHECK_LABEL = i18n._(CHECK_SOURCES_LABEL)
export const DEV_NOTE = 'Run a plugin you are writing straight from its folder. Turn this on only if you write plugins.'

export function listed(id: string, enabled = true): Listed {
  return {
    kind: 'installed',
    installed: {
      schema: 1,
      id,
      version: '1.0.0',
      source: { kind: 'file', name: 'x.hewplugin' },
      installed_at_ms: 1,
      grant: [],
      optional_granted: [],
      enabled,
      startup_allowed: false,
      data_version: 1,
      signer: null,
    },
    manifest: { id, name: `Name of ${id}`, version: '1.0.0', permissions: [], icon: 'icon.png' },
    previous_version: null,
  }
}

export const unreadable = (id: string): Listed => ({ kind: 'unreadable', id, reason: 'bad record' })

export interface FakeOptions {
  tier?: 'web' | 'desktop'
  rows?: Listed[]
  /** Developer mode as the shell first says (desktop only). */
  devMode?: boolean
  /** Replaces `list()`, for a list that never answers or that fails. */
  list?: () => Promise<Listed[]>
}

export function settingsInstaller({ tier = 'web', rows = [], devMode = false, list }: FakeOptions = {}) {
  let current = rows
  let shellSays = devMode
  const listeners = new Set<() => void>()
  const calls: string[] = []
  const count = (name: string): number => calls.filter((c) => c === name).length
  /** What the next `setDevMode` does instead of the usual. */
  const next: { setDevMode: ((on: boolean) => Promise<boolean>) | null } = { setDevMode: null }
  const base = {
    tier,
    list: () => {
      calls.push('list')
      return list === undefined ? Promise.resolve(current) : list()
    },
    iconUrl: async () => {
      calls.push('iconUrl')
      return null
    },
    indexView: async () => {
      calls.push('indexView')
      return null
    },
    indexRefresh: async () => {
      calls.push('indexRefresh')
      return null
    },
    onChanged: (fn: () => void) => {
      listeners.add(fn)
      return () => void listeners.delete(fn)
    },
  }
  const desktop = {
    devMode: async () => {
      calls.push('devMode')
      return shellSays
    },
    setDevMode: async (on: boolean) => {
      calls.push(`setDevMode:${String(on)}`)
      const instead = next.setDevMode
      next.setDevMode = null
      if (instead !== null) return instead(on)
      shellSays = on
      return on
    },
  }
  return {
    inst: (tier === 'desktop' ? { ...base, ...desktop } : base) as unknown as PluginInstaller,
    calls,
    count,
    listeners,
    next,
    shellSays: (on: boolean): void => void (shellSays = on),
    set: (now: Listed[]): void => {
      current = now
      listeners.forEach((l) => l())
    },
  }
}
