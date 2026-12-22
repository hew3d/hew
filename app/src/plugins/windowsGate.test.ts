/**
 * The plugin window gate, one constant per tier (CB-RULINGS R43, R45): the
 * constants as committed, and the test-hook build's way to turn windows on
 * for a session.
 */

import { readFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { afterEach, describe, expect, it, vi } from 'vitest'
import * as LogStore from '../log/LogStore'
import {
  allowPluginWindowsForSession,
  checkLinuxPreconnect,
  engineBarrierHeld,
  LINUX_PRECONNECT_REFUSAL,
  onPluginWindowsGate,
  PLUGIN_WINDOWS,
  PLUGIN_WINDOWS_ON_LINUX_DESKTOP,
  PLUGIN_WINDOWS_ON_MACOS_DESKTOP,
  PLUGIN_WINDOWS_ON_WEB,
  PLUGIN_WINDOWS_ON_WINDOWS_DESKTOP,
  pluginWindowsOn,
  pluginWindowsOnWindows,
  resetPluginWindowsGate,
  WINDOWS_DESKTOP_REFUSAL,
  WINDOWS_REFUSAL,
  windowGateFor,
  windowTier,
  type WindowTier,
} from './windowsGate'

const HERE = dirname(fileURLToPath(import.meta.url))
const TIERS: WindowTier[] = ['web', 'linux-desktop', 'macos-desktop', 'windows-desktop']

describe('plugin windows, per tier', () => {
  afterEach(() => resetPluginWindowsGate())

  it('are committed on for the web and the macOS, Linux and Windows desktops for the preview (R50, R52)', () => {
    expect(PLUGIN_WINDOWS_ON_WEB).toBe(true)
    expect(PLUGIN_WINDOWS_ON_LINUX_DESKTOP).toBe(true)
    expect(PLUGIN_WINDOWS_ON_MACOS_DESKTOP).toBe(true)
    expect(PLUGIN_WINDOWS_ON_WINDOWS_DESKTOP).toBe(true)
    expect(pluginWindowsOnWindows()).toBe(true)
    expect(PLUGIN_WINDOWS).toEqual({
      web: PLUGIN_WINDOWS_ON_WEB,
      'linux-desktop': PLUGIN_WINDOWS_ON_LINUX_DESKTOP,
      'macos-desktop': PLUGIN_WINDOWS_ON_MACOS_DESKTOP,
      'windows-desktop': PLUGIN_WINDOWS_ON_WINDOWS_DESKTOP,
    })
    for (const tier of TIERS) expect(pluginWindowsOn(tier)).toBe(PLUGIN_WINDOWS[tier])
  })

  it('follow the constant, either way', () => {
    for (const tier of TIERS) {
      expect(pluginWindowsOn(tier, false)).toBe(false)
      expect(pluginWindowsOn(tier, true)).toBe(true)
    }
    expect(pluginWindowsOnWindows(false)).toBe(false)
    expect(pluginWindowsOnWindows(true)).toBe(true)
  })

  it('name the tier in what a plugin is told, and keep the Windows words of R43', () => {
    expect(WINDOWS_DESKTOP_REFUSAL).toBe('Plugin windows are not available on Windows yet.')
    expect(WINDOWS_REFUSAL['macos-desktop']).toBe('Plugin windows are not available on macOS yet.')
    expect(new Set(Object.values(WINDOWS_REFUSAL)).size).toBe(TIERS.length)
  })

  it('find the tier from the platform and the system', () => {
    const none = { isMac: false, isWindows: false }
    expect(windowTier('web', { isMac: true, isWindows: false })).toBe('web')
    expect(windowTier('web', { isMac: false, isWindows: true })).toBe('web')
    expect(windowTier('desktop', none)).toBe('linux-desktop')
    expect(windowTier('desktop', { isMac: true, isWindows: false })).toBe('macos-desktop')
    expect(windowTier('desktop', { isMac: false, isWindows: true })).toBe('windows-desktop')
  })

  it('can be turned on for the session, on every tier, which is heard', () => {
    const heard = vi.fn()
    const stop = onPluginWindowsGate(heard)
    allowPluginWindowsForSession()
    for (const tier of TIERS) expect(pluginWindowsOn(tier, false)).toBe(true)
    expect(heard).toHaveBeenCalledTimes(1)
    stop()
  })

  it('are read by every host but Shop for its own tier, and turned on only in a test-hook build', () => {
    const host = readFileSync(join(HERE, 'host.ts'), 'utf8')
    expect(host).toMatch(/const tier = platform === 'shop' \? null : windowTier\(platform, \{ isMac, isWindows \}\)/)
    expect(host).toMatch(/const windowGate = tier === null \? undefined : windowGateFor\(tier\)/)
    expect(host).toMatch(/if \(tier === 'linux-desktop' && isTauri\) void checkLinuxPreconnect\(/)
    expect(host).toMatch(
      /if \(import\.meta\.env\.DEV \|\| import\.meta\.env\.VITE_HEW_TEST === '1'\) \{\s*hooks\.allowPluginWindows = allowPluginWindowsForSession\s*hooks\.allowWindowsOnWindows = allowPluginWindowsForSession\s*\}/,
    )
    expect(host.match(/allowPluginWindowsForSession/g)).toHaveLength(3)
  })
})

describe('plugin windows on the Linux desktop, and link preconnect (R45, F5)', () => {
  afterEach(() => {
    resetPluginWindowsGate()
    LogStore.clear()
  })

  it('stay shut until the shell says link preconnect is off in this webview', async () => {
    const gate = windowGateFor('linux-desktop')
    expect(engineBarrierHeld('linux-desktop')).toBe(false)
    expect(gate.pluginWindows()).toBe(false)
    expect(gate.refusal).toBe(LINUX_PRECONNECT_REFUSAL)
    const heard = vi.fn()
    const stop = onPluginWindowsGate(heard)
    const invoke = vi.fn(async () => true)
    await checkLinuxPreconnect(invoke)
    expect(invoke).toHaveBeenCalledWith('plugin_link_preconnect_off')
    expect(heard).toHaveBeenCalledTimes(1)
    expect(gate.pluginWindows()).toBe(PLUGIN_WINDOWS_ON_LINUX_DESKTOP)
    stop()
  })

  for (const [label, invoke] of [
    ['the shell says it is not', async () => false],
    ['the shell answers anything but true', async () => 'yes'],
    ['the shell has no such command', async () => Promise.reject(new Error('command plugin_link_preconnect_off not found'))],
  ] as const) {
    it(`are refused on that run when ${label}, with the reason, even in a test-hook session`, async () => {
      allowPluginWindowsForSession()
      await checkLinuxPreconnect(invoke as (command: string) => Promise<unknown>)
      const gate = windowGateFor('linux-desktop')
      expect(gate.pluginWindows()).toBe(false)
      expect(gate.refusal).toBe(LINUX_PRECONNECT_REFUSAL)
      expect(LogStore.getEntries().map((e) => e.message)).toContain('[linux_link_preconnect]')
    })
  }

  it('do not touch the other tiers', async () => {
    await checkLinuxPreconnect(async () => false)
    for (const tier of ['web', 'macos-desktop', 'windows-desktop'] as const) {
      expect(engineBarrierHeld(tier)).toBe(true)
      expect(windowGateFor(tier).pluginWindows()).toBe(PLUGIN_WINDOWS[tier])
      expect(windowGateFor(tier).refusal).toBe(WINDOWS_REFUSAL[tier])
    }
  })
})
