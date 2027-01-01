// @vitest-environment jsdom
/**
 * D6 for the Mac layout: every entry the list marks for it and offers on the
 * platform is rendered by the tabs, and the tabs draw no setting the list
 * does not have. Preview and production builds alike.
 */
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { pagesWithItems, resolveAvailableItems, resolveText, isSettingEntry, settingDomId } from './settingsList'
import { SettingsWindow } from './SettingsWindow'

const env = vi.hoisted(() => ({ updater: false, supported: false }))
vi.mock('../io/fileHost', async (original) => ({
  ...(await original<typeof import('../io/fileHost')>()),
  isTauri: true,
}))
vi.mock('../platform', async (original) => ({
  ...(await original<typeof import('../platform')>()),
  isMac: true,
}))
vi.mock('../updater/updateIpc', async (original) => ({
  ...(await original<typeof import('../updater/updateIpc')>()),
  updaterAvailable: () => Promise.resolve(env.updater),
  updateAutoGet: () => Promise.resolve({ supported: env.supported, enabled: true }),
}))
vi.mock('@tauri-apps/api/core', async (original) => ({
  ...(await original<typeof import('@tauri-apps/api/core')>()),
  invoke: async (cmd: string) =>
    cmd === 'get_server_setting' ? { mode: 'cloud', origin: 'https://app.hew3d.com', uploadKey: '' } : cmd === 'plugin_list' ? [] : undefined,
}))
vi.mock('@tauri-apps/api/event', () => ({ listen: async () => () => {}, emit: async () => {} }))
vi.mock('@tauri-apps/api/webviewWindow', () => ({
  getCurrentWebviewWindow: () => ({ listen: async () => () => {} }),
}))

beforeEach(() => localStorage.clear())

describe.each([
  ['with an updater', true, true],
  ['without one', false, false],
])('Mac parity %s', (_n, updater, supported) => {
  it('renders what the list offers', async () => {
    Object.assign(env, { updater, supported })
    const items = await resolveAvailableItems('mac')
    expect(items.some((i) => i.id === 'plugins')).toBe(true)
    render(<SettingsWindow />)
    const pages = pagesWithItems(items, 'mac')
    await waitFor(() =>
      expect(screen.getAllByRole('tab').map((t) => t.id)).toEqual(pages.map((p) => `settings-tab-${p.id}`)),
    )
    for (const page of pages) {
      fireEvent.click(document.getElementById(`settings-tab-${page.id}`)!)
      const panel = screen.getByRole('tabpanel')
      expect(panel.id).toBe(`settings-pane-${page.id}`)
      const mine = items.filter((i) => i.page === page.id)
      for (const item of mine) {
        await waitFor(() => expect(document.getElementById(settingDomId(item.id)), item.id).not.toBeNull())
        if (isSettingEntry(item)) {
          expect(document.getElementById(settingDomId(item.id))).toHaveAccessibleName(
            new RegExp(resolveText(item.label)),
          )
        }
      }
      const blocks = mine.filter((i) => !isSettingEntry(i)).map((i) => document.getElementById(settingDomId(i.id))!)
      const listed = new Set<string>(mine.map((i) => settingDomId(i.id)))
      for (const el of panel.querySelectorAll('select, input[type="checkbox"], input[type="range"], [role="radiogroup"], [role="switch"]')) {
        if (blocks.some((b) => b.contains(el))) continue
        expect(listed.has(el.id), `${page.id}: ${el.outerHTML.slice(0, 80)}`).toBe(true)
      }
    }
  })
})
