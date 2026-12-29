/**
 * The plugin smoke set on the production desktop build (the web half is
 * app/e2e/smoke-plugins.spec.ts): an installed plugin's action runs from its
 * menu item and from its toolbar button, and its window opens. It uses no
 * dev-server module and no probe.
 *
 * Installing and uninstalling are not driven here: both ask in native dialogs,
 * which WebDriver cannot reach, so the plugin is seeded installed. The menus
 * are native too, so the menu item is chosen by sending the shell's own
 * menu event from the page, which the app's listener receives as it receives
 * the shell's.
 */

import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { seedPlugin } from '../helpers/seedPlugin'

export {}

const FIXTURE = resolve(dirname(fileURLToPath(import.meta.url)), '../../../../plugins/examples/menus')
const ID = 'com.example.menus'

type SmokeWindow = Window & {
  __hew_test?: { isReady(): boolean; getObjectCount(): number; plugins?: { states(): Record<string, string> } }
}

const objectCount = (): Promise<number> => browser.execute(() => (window as SmokeWindow).__hew_test!.getObjectCount())

async function expectObjects(count: number, what: string): Promise<void> {
  await browser.waitUntil(async () => (await objectCount()) === count, { timeout: 30_000, timeoutMsg: `${what} added no marker` })
}

/** The tool rail row that is the plugin toolbar's button, once it can be
 *  pressed: it is disabled while the plugin's last command is still running,
 *  which can outlast the change that command made. */
async function toolbarButton(label: string) {
  const button = await $(`[aria-label="Tool rail"]`).$(`button*=${label}`)
  await button.waitForEnabled({ timeout: 30_000 })
  return button
}

describe('Hew desktop, production build: a plugin', () => {
  it('runs from its menu item and its toolbar button, and opens its window', async () => {
    const pluginDir = process.env.HEW_E2E_PLUGIN_DIR
    if (pluginDir === undefined) throw new Error('HEW_E2E_PLUGIN_DIR is not set (see wdio.conf.ts)')
    seedPlugin(pluginDir, FIXTURE)
    await browser.setWindowSize(1280, 800)
    await browser.execute(() => localStorage.setItem('hew.settings.showWelcome', 'false'))
    await browser.refresh()
    await browser.waitUntil(
      async () =>
        (await browser.execute((id: string) => {
          const h = (window as SmokeWindow).__hew_test
          return h?.isReady() === true && h.plugins?.states()[id] !== undefined
        }, ID)) === true,
      { timeout: 60_000, timeoutMsg: 'the seeded plugin never loaded' },
    )
    const before = await objectCount()

    await browser.execute(async (id: string) => {
      const internals = (window as unknown as { __TAURI_INTERNALS__: { invoke(cmd: string, args: unknown): Promise<unknown> } })
        .__TAURI_INTERNALS__
      await internals.invoke('plugin:event|emit', { event: 'menu-action', payload: `plugin:${id}:add-marker` })
    }, ID)
    await expectObjects(before + 1, 'the menu item')

    await (await toolbarButton('Add Marker')).click()
    await expectObjects(before + 2, 'the toolbar button')

    await (await toolbarButton('Marker Log')).click()
    await (await $('iframe[sandbox][title="Marker Log"]')).waitForExist({ timeout: 30_000 })
  })
})
