/**
 * The hold plugin (`app/e2e/fixtures/hold-plugin/`) in the desktop shell: a
 * command that holds the document until the Release button in the plugin's
 * window is clicked. For tests only.
 *
 * The desktop installs a package only from its native file picker, which
 * WebDriver cannot drive, so `seedHoldPlugin` writes the installed form into
 * a throwaway plugin folder and `wdio.conf.ts` points the app at it with
 * `HEW_PLUGIN_DIR`. Plugins are a Preview feature: the binary under test has
 * to be built with `HEW_PREVIEW=1`, and `enableHoldPlugin` turns the feature
 * on, so specs that do not call it see no plugin.
 *
 * Open the window before starting a hold. A hold nobody releases ends by
 * itself after 45 seconds.
 */

import { cpSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'

const FIXTURE = resolve(dirname(fileURLToPath(import.meta.url)), '../../../../app/e2e/fixtures/hold-plugin')
const ID = 'com.example.hold-test'
const FRAME = 'iframe[sandbox][title="Hold Test"]'

/** Writes the plugin, installed and enabled, under `pluginDir` (the folder
 *  `HEW_PLUGIN_DIR` names). */
export function seedHoldPlugin(pluginDir: string): void {
  const folder = join(pluginDir, ID)
  mkdirSync(folder, { recursive: true })
  cpSync(FIXTURE, join(folder, 'files'), { recursive: true })
  const manifest = readFileSync(join(FIXTURE, 'hew-plugin.json'), 'utf8')
  writeFileSync(join(folder, 'hew-plugin.json'), manifest)
  const { version, permissions } = JSON.parse(manifest) as { version: string; permissions: string[] }
  writeFileSync(
    join(folder, 'installed.json'),
    JSON.stringify({
      schema: 1,
      id: ID,
      version,
      source: { kind: 'file', name: 'hold-test.hewplugin' },
      installed_at_ms: 0,
      grant: permissions,
      enabled: true,
      data_version: 0,
    }),
  )
}

interface PluginHooks {
  states(): Record<string, string>
  allowPluginWindows?: () => void
  openWindow(id: string, window: string): Promise<void>
  runItem(id: string): Promise<string>
}
type HoldWindow = Window & { __hew_test?: { isReady(): boolean; plugins?: PluginHooks } }

/** Turns the Plugins feature on, reloads, and opens the plugin's window. */
export async function enableHoldPlugin(): Promise<void> {
  // On a small virtual screen the viewport leaves a plugin window no room.
  await browser.setWindowSize(1280, 800)
  await browser.execute(() => {
    localStorage.setItem('hew.settings.showWelcome', 'false')
    localStorage.setItem('hew.settings.preview', JSON.stringify({ off: [], on: ['plugins'] }))
  })
  await browser.refresh()
  await browser.waitUntil(
    async () =>
      (await browser.execute((id: string) => {
        const h = (window as HoldWindow).__hew_test
        return h?.isReady() === true && h.plugins?.states()[id] !== undefined
      }, ID)) === true,
    { timeout: 60_000, timeoutMsg: 'the hold plugin never loaded (is this a HEW_PREVIEW=1 build?)' },
  )
  await browser.execute((id: string) => {
    const plugins = (window as HoldWindow).__hew_test!.plugins!
    plugins.allowPluginWindows?.()
    void plugins.openWindow(id, 'main')
  }, ID)
  await (await $(FRAME)).waitForExist({ timeout: 30_000 })
}

/** Runs the plugin's menu item (the desktop's menus are native, so not by a
 *  click). `withWrite` draws one box before holding. */
export async function startHold(withWrite = false): Promise<void> {
  await browser.execute(
    (item: string) => {
      void (window as HoldWindow).__hew_test!.plugins!.runItem(item)
    },
    `plugin:${ID}:${withWrite ? 'hold-write' : 'hold'}`,
  )
}

/** Clicks Release in the plugin's window. */
export async function releaseHold(): Promise<void> {
  const frame = await $(FRAME)
  // The window is inert, under a shield of Hew's, until the pointer is over
  // it: move to the point itself, since the shield covers the frame element.
  // (WebKitWebDriver will not even measure an inert element, so the page does.)
  const at = await browser.execute((selector: string) => {
    const r = document.querySelector(selector)!.getBoundingClientRect()
    return { x: Math.round(r.x + r.width / 2), y: Math.round(r.y + r.height / 2) }
  }, FRAME)
  await browser.action('pointer').move(at).perform()
  await browser.switchFrame(frame)
  try {
    await (await $('#release')).click()
  } finally {
    await browser.switchFrame(null)
  }
}
