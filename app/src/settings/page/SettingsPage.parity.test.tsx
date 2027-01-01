// @vitest-environment jsdom
/**
 * D6: every entry available on the platform and marked for the new layout is
 * drawn by it, and the layout draws no setting the list does not have. Runs
 * in the preview and the production build alike.
 */
import { waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import {
  isSettingEntry,
  pagesWithItems,
  resolveAvailableItems,
  settingDomId,
} from '../settingsList'
import { all, control, goTo, navButton, renderPage } from './pageKit'

const env = vi.hoisted(() => ({ desktop: false, updater: false, supported: false }))
vi.mock('../../io/fileHost', async (original) => ({
  ...(await original<typeof import('../../io/fileHost')>()),
  get isTauri() {
    return env.desktop
  },
}))
vi.mock('../../updater/updateIpc', async (original) => ({
  ...(await original<typeof import('../../updater/updateIpc')>()),
  updaterAvailable: () => Promise.resolve(env.updater),
  updateAutoGet: () => Promise.resolve({ supported: env.supported, enabled: true }),
}))
vi.mock('@tauri-apps/api/core', async (original) => ({
  ...(await original<typeof import('@tauri-apps/api/core')>()),
  invoke: async (cmd: string) =>
    cmd === 'get_server_setting' ? { mode: 'cloud', origin: 'https://app.hew3d.com', uploadKey: '' } : cmd === 'plugin_list' ? [] : undefined,
}))
vi.mock('@tauri-apps/api/event', () => ({ listen: async () => () => {}, emit: async () => {} }))

beforeEach(() => localStorage.clear())

const PLATFORMS = [
  ['web', { desktop: false, updater: false, supported: false }],
  ['a desktop copy that installs updates itself', { desktop: true, updater: true, supported: true }],
  ['a desktop copy that cannot', { desktop: true, updater: true, supported: false }],
  ['a desktop copy with no updater', { desktop: true, updater: false, supported: false }],
] as const

describe.each(PLATFORMS)('parity on %s', (_name, platform) => {
  it('draws what the list offers', async () => {
    Object.assign(env, platform)
    const items = await resolveAvailableItems('new')
    expect(items.some((i) => i.id === 'plugins')).toBe(true)
    renderPage()
    const pages = pagesWithItems(items, 'new')
    await waitFor(() =>
      expect(all('[id^="settings-nav-"]').map((e) => e.id)).toEqual(pages.map((p) => `settings-nav-${p.id}`)),
    )
    const listed = new Set<string>(items.map((i) => i.id))
    for (const page of pages) {
      expect(navButton(page.id)).not.toBeNull()
      goTo(page.id)
      const mine = items.filter((i) => i.page === page.id)
      await waitFor(() => {
        for (const item of mine) expect(control(item.id), item.id).toBeInTheDocument()
      })
      const drawn = all('[data-settings-item]').map((e) => e.getAttribute('data-settings-item')!)
      expect(drawn, page.id).toEqual(mine.map((i) => i.id))
      // A control outside a block belongs to a listed setting.
      const blocks = mine.filter((i) => !isSettingEntry(i)).map((i) => document.getElementById(settingDomId(i.id))!)
      for (const el of all('[role="switch"], [role="slider"], [role="radiogroup"], select, input[type="range"], input[type="checkbox"]')) {
        if (blocks.some((b) => b.contains(el))) continue
        expect(listed.has(el.id.replace(/^settings-/, '')), `${page.id}: ${el.outerHTML.slice(0, 80)}`).toBe(true)
      }
    }
  })
})
