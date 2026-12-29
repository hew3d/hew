import { readFileSync } from 'node:fs'
import { join } from 'node:path'
import { expect, test } from './helpers/test'
import { IndexWeb } from './helpers/pluginIndexFixture'
import {
  EXAMPLES_DIR,
  closeLibrary,
  examplePackage,
  objectCount,
  openInstalled,
  openPluginList,
  openPlugins,
  waitForState,
} from './helpers/pluginRealm'

/**
 * The plugin smoke set, on both builds (the other plugin specs run on the
 * preview build only, see preview-only-specs.json): a listed plugin is
 * installed, its action runs from a menu item and from a toolbar button, its
 * window opens, and it is uninstalled. It uses no dev-server module and no
 * probe. The desktop half is shells/tauri/e2e/production/plugin-smoke.e2e.ts.
 */

test.setTimeout(150_000)

declare global {
  interface Window {
    __hew_test?: import('../src/test/harness').HewTestHarness
  }
}

test('a listed plugin installs, runs from its menu and toolbar, opens its window and uninstalls', async ({ page }) => {
  const menus = examplePackage('menus')
  const manifest = JSON.parse(readFileSync(join(EXAMPLES_DIR, 'menus', 'hew-plugin.json'), 'utf8')) as Record<string, unknown>
  const web = new IndexWeb()
  web.configure({ extra: [{ source: 'core', manifest, pkg: menus.buffer }] })
  await web.install(page)
  await page.setViewportSize({ width: 1280, height: 800 })
  await page.goto('/')
  await page.waitForFunction(() => window.__hew_test?.isReady() === true, null, { timeout: 90_000 })

  await openPlugins(page)
  await openPluginList(page)
  const library = page.getByRole('dialog', { name: 'Library' })
  await library.locator(`[data-plugin-listed="${menus.id}"]`).getByRole('button', { name: /^Install/ }).click()
  const sheet = page.getByRole('dialog', { name: `Install ${menus.name}?` })
  await sheet.getByRole('button', { name: 'Install', exact: true }).click()
  await expect(sheet).toBeHidden()
  await openInstalled(page)
  await waitForState(page, menus.id, 'enabled')
  await closeLibrary(page)

  const before = await objectCount(page)
  const bar = page.getByTestId('menu-bar')
  await bar.getByRole('button', { name: 'Tools', exact: true }).click()
  await bar.getByText('Add Marker', { exact: true }).click()
  await expect.poll(() => objectCount(page), { timeout: 30_000 }).toBe(before + 1)

  const rail = page.getByRole('complementary', { name: 'Tool rail' })
  await rail.getByRole('button', { name: 'Add Marker' }).click()
  await expect.poll(() => objectCount(page), { timeout: 30_000 }).toBe(before + 2)

  await rail.getByRole('button', { name: 'Marker Log' }).click()
  await expect(page.locator('iframe[sandbox][title="Marker Log"]')).toBeVisible({ timeout: 30_000 })

  await openPlugins(page)
  await openInstalled(page)
  await library.locator(`[data-plugin-row="${menus.id}"]`).locator('.hwplg-name').click()
  await library.locator(`[data-uninstall="${menus.id}"]`).click()
  await library.locator(`[data-uninstall-confirm="${menus.id}"]`).click()
  await expect(library.locator(`[data-plugin-row="${menus.id}"]`)).toHaveCount(0)
  await closeLibrary(page)
  await expect(page.locator('iframe[sandbox][title="Marker Log"]')).toHaveCount(0)
  await expect(rail.getByRole('button', { name: 'Add Marker' })).toHaveCount(0)
})
