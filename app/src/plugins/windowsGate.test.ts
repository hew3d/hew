/**
 * The plugin window gate, one constant per tier (CB-RULINGS R43, R45): the
 * constants as committed, and the test-hook build's way to turn windows on
 * for a session. A Linux webview that cannot turn link preconnect off opens
 * windows too, and warns (windowWarning.ts).
 */

import { readFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { afterEach, describe, expect, it, vi } from 'vitest'
import * as LogStore from '../log/LogStore'
import {
  allowPluginWindowsForSession,
  checkLinuxPreconnect,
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

describe('plugin windows on the Linux desktop, and link preconnect', () => {
  afterEach(() => {
    resetPluginWindowsGate()
    LogStore.clear()
  })

  const logged = () => LogStore.getEntries().map((e) => e.message)

  it('are open before the shell has answered', () => {
    const gate = windowGateFor('linux-desktop')
    expect(gate.pluginWindows()).toBe(PLUGIN_WINDOWS_ON_LINUX_DESKTOP)
    expect(gate.refusal).toBe(WINDOWS_REFUSAL['linux-desktop'])
  })

  for (const [label, invoke] of [
    ['the shell says it is off', async () => true],
    ['the shell says it is not', async () => false],
    ['the shell answers anything but true', async () => 'yes'],
    ['the shell has no such command', async () => Promise.reject(new Error('command plugin_link_preconnect_off not found'))],
  ] as const) {
    it(`stay open when ${label}, and nothing is refused; whoever shows the warning hears of the answer`, async () => {
      const asked = vi.fn(invoke as (command: string) => Promise<unknown>)
      const heard = vi.fn()
      const stop = onPluginWindowsGate(heard)
      await checkLinuxPreconnect(asked)
      expect(asked).toHaveBeenCalledWith('plugin_link_preconnect_off')
      expect(heard).toHaveBeenCalled()
      const gate = windowGateFor('linux-desktop')
      expect(gate.pluginWindows()).toBe(PLUGIN_WINDOWS_ON_LINUX_DESKTOP)
      expect(gate.refusal).toBe(WINDOWS_REFUSAL['linux-desktop'])
      expect(logged()).not.toContain('[linux_link_preconnect]')
      stop()
    })
  }

  it('leave no linux_link_preconnect refusal behind: not in the app, the ledger or its copy', () => {
    for (const path of [join(HERE, 'windowsGate.ts'), join(HERE, 'errorCopy.ts'), join(HERE, '../../../corpus/refusals/LEDGER.tsv')]) {
      expect(readFileSync(path, 'utf8'), path).not.toContain('linux_link_preconnect')
    }
  })

  it('are not described as refused on an old WebKitGTK', () => {
    const guide = readFileSync(join(HERE, '../../../docs/agents/PLUGINS.md'), 'utf8').replace(/\s+/g, ' ')
    expect(guide).not.toMatch(/refuses plugin windows where it cannot/)
    expect(guide).not.toMatch(/on, with WebKitGTK 2\.42 or newer/)
    expect(guide).not.toMatch(/2\.42 the answer says so/)
  })
})
