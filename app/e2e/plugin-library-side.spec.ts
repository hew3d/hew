import { readFileSync } from 'node:fs'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { expect, test, type Locator, type Page } from '@playwright/test'
import { requiresPreview } from './helpers/preview'
import { boot, bootWithPlugins, closeLibrary, installPackage, openPlugins, openPluginList, switchOn, type Pkg } from './helpers/pluginRealm'
import { IndexWeb, LIST_URL, restart } from './helpers/pluginIndexFixture'

/**
 * The Library's Plugins side on the web: the switch, both sides' views, both
 * forms (grid and list) with each view's own memory, search and its
 * no-match line, the empty state, and a list that cannot be reached. The
 * list and its sources come from corpus/plugins/index-fixture, which holds an
 * update (alpha 1.2.0 over the installed 1.0.0), a plugin that needs a newer
 * Hew (gamma), and a blocked plugin only when a test asks for one (`blocks`).
 */

requiresPreview('plugins')
test.setTimeout(240_000)

const HERE = dirname(fileURLToPath(import.meta.url))
const PACKAGES = resolve(HERE, '../../corpus/plugins/index-fixture/packages')
const ALPHA = 'com.example.alpha'
const BETA = 'com.example.beta'
const GAMMA = 'com.example.gamma'
const SHEETS = 'com.example.sheets'

const pkgOf = (file: string, id: string, name: string): Pkg => ({ buffer: readFileSync(join(PACKAGES, file)), id, name })
const alpha = pkgOf('alpha-1.0.0.hewplugin', ALPHA, 'Alpha')
const sheets = pkgOf('sheets-1.0.0.hewplugin', SHEETS, 'Sheets')

const library = (page: Page): Locator => page.getByRole('dialog', { name: 'Library' })
const sideSwitch = (page: Page): Locator => library(page).getByTestId('library-side-switch')
const sidebar = (page: Page): Locator => library(page).locator('.hwlib__sidebar')
const getPlugins = (page: Page): Locator => library(page).getByRole('region', { name: 'Get plugins' })
const installedGrid = (page: Page): Locator => library(page).getByRole('grid', { name: 'Plugins' })
const listedGrid = (page: Page): Locator => library(page).getByRole('grid', { name: 'Hew plugin list' })
const search = (page: Page): Locator => library(page).getByRole('textbox', { name: 'Search plugins…' })
const card = (page: Page, id: string): Locator => page.locator(`[data-plugin-listed="${id}"]`)
const installedRow = (page: Page, id: string): Locator => page.locator(`[data-plugin-row="${id}"]`)
const gridButton = (page: Page): Locator => library(page).getByRole('button', { name: 'Grid view' })
const listButton = (page: Page): Locator => library(page).getByRole('button', { name: 'List view' })

/** The Library's Plugins side with the list routed; the cache starts empty. */
async function startSide(page: Page, web: IndexWeb, options: Parameters<IndexWeb['configure']>[0] = {}): Promise<void> {
  web.configure(options)
  await web.install(page)
  await page.setViewportSize({ width: 1280, height: 800 })
  await bootWithPlugins(page)
}

test('with the preview switch off, the Library has no side switch', async ({ page }) => {
  await boot(page)
  await page.getByRole('button', { name: 'Library' }).click()
  await expect(library(page)).toBeVisible()
  await expect(sideSwitch(page)).toHaveCount(0)
  await closeLibrary(page)
})

test('the switch: Library is selected first; Plugins shows Installed and Get plugins only', async ({ page }) => {
  await switchOn(page)
  await boot(page)
  await page.getByRole('button', { name: 'Library' }).click()
  await expect(library(page)).toBeVisible()
  await expect(sideSwitch(page).getByRole('button', { name: 'Library' })).toHaveAttribute('aria-pressed', 'true')
  await expect(sideSwitch(page).getByRole('button', { name: 'Plugins' })).toHaveAttribute('aria-pressed', 'false')
  await expect(library(page).getByRole('tablist', { name: 'Category' })).toBeVisible()

  await sideSwitch(page).getByRole('button', { name: 'Plugins' }).click()
  await expect(sideSwitch(page).getByRole('button', { name: 'Plugins' })).toHaveAttribute('aria-pressed', 'true')
  await expect(sidebar(page).getByText('Installed', { exact: true })).toBeVisible()
  await expect(sidebar(page).getByText('Get plugins', { exact: true })).toBeVisible()
  for (const gone of ['Categories', 'Collections', 'Sources']) {
    await expect(library(page).getByText(gone, { exact: true })).toHaveCount(0)
  }
  await expect(library(page).getByRole('tablist', { name: 'Category' })).toHaveCount(0)
  await expect(library(page).getByRole('radiogroup', { name: 'Scope' })).toHaveCount(0)
  await expect(library(page).getByText('Installed plugins', { exact: true })).toBeVisible()

  await sideSwitch(page).getByRole('button', { name: 'Library' }).click()
  await expect(sideSwitch(page).getByRole('button', { name: 'Library' })).toHaveAttribute('aria-pressed', 'true')
  await expect(library(page).getByRole('tablist', { name: 'Category' })).toBeVisible()
  await closeLibrary(page)
})

test('both views: Installed lists what is installed; Hew plugin list lists the fixture list', async ({ page }) => {
  const web = new IndexWeb()
  await startSide(page, web)
  await expect(library(page).getByText('No plugins are installed.', { exact: true })).toBeVisible()
  await openPluginList(page)
  await expect(getPlugins(page)).toBeVisible()
  for (const id of [ALPHA, BETA, GAMMA, SHEETS]) await expect(card(page, id)).toBeVisible()
  await closeLibrary(page)
})

test('the fixture list: an update, a plugin that needs a newer Hew, and a blocked plugin', async ({ page }) => {
  const web = new IndexWeb()
  await startSide(page, web, { blocks: [BETA] })
  await installPackage(page, alpha)
  // The installed 1.0.0 is behind the list's 1.2.0: the row offers it, and the switch's Plugins segment carries the dot.
  await expect(installedRow(page, ALPHA)).toContainText('Update 1.2.0')
  await expect(sideSwitch(page).locator('[data-plugin-update-dot]')).toHaveCount(1)
  await openPluginList(page)
  await expect(card(page, GAMMA)).toContainText('Needs Hew')
  await expect(card(page, GAMMA).getByRole('button', { name: /^Install/ })).toHaveCount(0)
  await expect(card(page, BETA)).toContainText(/blocked/i)
  await expect(card(page, BETA).getByRole('button', { name: /^Install/ })).toHaveCount(0)
  await closeLibrary(page)
})

test('both forms: each view shows grid or list, and its buttons switch it', async ({ page }) => {
  const web = new IndexWeb()
  await startSide(page, web)
  await installPackage(page, alpha)
  await installPackage(page, sheets)
  await expect(installedGrid(page)).toHaveAttribute('data-plugin-form', 'list')
  await expect(listButton(page)).toHaveAttribute('aria-pressed', 'true')
  await gridButton(page).click()
  await expect(installedGrid(page)).toHaveAttribute('data-plugin-form', 'grid')
  await expect(gridButton(page)).toHaveAttribute('aria-pressed', 'true')
  await expect(installedRow(page, ALPHA)).toBeVisible()
  await listButton(page).click()
  await expect(installedGrid(page)).toHaveAttribute('data-plugin-form', 'list')

  await openPluginList(page)
  await expect(listedGrid(page)).toHaveAttribute('data-plugin-form', 'grid')
  await listButton(page).click()
  await expect(listedGrid(page)).toHaveAttribute('data-plugin-form', 'list')
  await expect(card(page, SHEETS)).toContainText('Installed')
  await gridButton(page).click()
  await expect(listedGrid(page)).toHaveAttribute('data-plugin-form', 'grid')
  await closeLibrary(page)
})

test('per-view memory: each view keeps its own form across closing, reopening and restarting; the Library side does not change them', async ({
  page,
}) => {
  const web = new IndexWeb()
  await startSide(page, web)
  await installPackage(page, alpha)
  await gridButton(page).click()
  await openPluginList(page)
  await listButton(page).click()
  await closeLibrary(page)

  await openPlugins(page)
  await expect(installedGrid(page)).toHaveAttribute('data-plugin-form', 'grid')
  await openPluginList(page)
  await expect(listedGrid(page)).toHaveAttribute('data-plugin-form', 'list')
  expect(await page.evaluate(() => localStorage.getItem('hew.plugins.view.installed'))).toBe('grid')
  expect(await page.evaluate(() => localStorage.getItem('hew.plugins.view.list'))).toBe('list')

  // The Library side's own toggle changes the Library's view only.
  await sideSwitch(page).getByRole('button', { name: 'Library' }).click()
  await library(page).getByRole('button', { name: 'List view' }).click()
  await sideSwitch(page).getByRole('button', { name: 'Plugins' }).click()
  await expect(installedGrid(page)).toHaveAttribute('data-plugin-form', 'grid')
  await openPluginList(page)
  await expect(listedGrid(page)).toHaveAttribute('data-plugin-form', 'list')

  // A restart keeps both choices.
  await restart(page)
  await openPlugins(page)
  await expect(installedGrid(page)).toHaveAttribute('data-plugin-form', 'grid')
  await openPluginList(page)
  await expect(listedGrid(page)).toHaveAttribute('data-plugin-form', 'list')
  await closeLibrary(page)
})

test('search: filters Installed by name and clears; text nothing matches says so', async ({ page }) => {
  const web = new IndexWeb()
  await startSide(page, web)
  await installPackage(page, alpha)
  await installPackage(page, sheets)
  await search(page).fill('Sheets')
  await expect(installedRow(page, SHEETS)).toBeVisible()
  await expect(installedRow(page, ALPHA)).toHaveCount(0)
  await search(page).fill('')
  await expect(installedRow(page, ALPHA)).toBeVisible()
  await expect(installedRow(page, SHEETS)).toBeVisible()

  await search(page).fill('zzz-nothing')
  await expect(library(page).getByText('No plugins match “zzz-nothing”.', { exact: true })).toBeVisible()
  await expect(installedRow(page, ALPHA)).toHaveCount(0)
  await expect(installedRow(page, SHEETS)).toHaveCount(0)
  await search(page).fill('')
  await expect(installedRow(page, ALPHA)).toBeVisible()
  await closeLibrary(page)
})

test('empty state: nothing installed says so and offers both ways in', async ({ page }) => {
  const web = new IndexWeb()
  await startSide(page, web)
  const empty = library(page).locator('.hwplg-empty')
  await expect(empty.getByText('No plugins are installed.', { exact: true })).toBeVisible()
  await expect(empty.getByRole('button', { name: 'Browse the Hew plugin list' })).toBeVisible()
  await expect(empty.getByRole('button', { name: 'Install from a file…' })).toBeVisible()
  await empty.getByRole('button', { name: 'Browse the Hew plugin list' }).click()
  await expect(listedGrid(page)).toBeVisible()
  await closeLibrary(page)
})

test('unreachable list: a notice with the error and Retry, and the sidebar mark; Retry brings the list back', async ({ page }) => {
  const web = new IndexWeb()
  web.override(LIST_URL, { status: 404, body: 'not found', type: 'text/plain' })
  await startSide(page, web)
  await openPluginList(page)
  await expect(getPlugins(page).getByRole('status')).toContainText('The server answered 404.')
  await expect(getPlugins(page).getByRole('button', { name: 'Retry' })).toBeVisible()
  await expect(sidebar(page).locator('[data-tone="warning"]')).toHaveCount(1)

  web.override(LIST_URL, { body: JSON.stringify(web.list) })
  await getPlugins(page).getByRole('button', { name: 'Retry' }).click()
  await expect(card(page, ALPHA)).toBeVisible()
  await expect(getPlugins(page).getByRole('status')).toHaveCount(0)
  await closeLibrary(page)
})
