import { readFileSync } from 'node:fs'
import { join, resolve, dirname } from 'node:path'
import { fileURLToPath } from 'node:url'
import { expect, test, type Locator, type Page, type TestInfo } from '@playwright/test'
import { isProductionShape, WALL_SKIP } from './helpers/preview'
import { bootWithPlugins, closeLibrary, closeSettings, installPackage, logLines, observe } from './helpers/pluginRealm'
import {
  PART_NAMES,
  PLUGIN_NAME,
  PLUGIN_NAME_DE,
  expectNoRefusalToast,
  makeNamedParts,
  partLabelsPackage,
  partLabelsWithBrokenGerman,
  setChecked,
  watchToasts,
} from './helpers/partLabels'
import { installFileStore } from './helpers/pluginStage'

/**
 * The Part Labels example's languages (M5-PLAN section 8, playtest steps
 * 22 to 27). Hew's language is changed in Settings > Language with a real
 * choice; the plugin's own choices are its menu items, found in the menu bar
 * by the name a person reads. The German strings are read from the example's
 * own locales/de.json, so the spec and the catalog cannot drift apart.
 */

test.setTimeout(240_000)

const HERE = dirname(fileURLToPath(import.meta.url))
const CATALOG = (lang: 'en' | 'de'): Record<string, string> =>
  JSON.parse(readFileSync(resolve(HERE, '../../plugins/examples/part-labels/locales', `${lang}.json`), 'utf8')) as Record<string, string>
const EN = CATALOG('en')
const DE = CATALOG('de')

/** Hew's own language, changed in Settings > Language with the select a person uses. */
async function setHewLanguage(page: Page, value: 'en' | 'de' | 'ar'): Promise<void> {
  await page.getByRole('button', { name: 'Settings' }).click()
  await page.getByRole('tab', { name: 'Language' }).click()
  await page.locator('#settings-language').selectOption(value)
  await expect(page.locator('html')).toHaveAttribute('lang', value)
  await closeSettings(page)
}

/**
 * The example's menu items sit under Hew's Tools menu (manifest `contributes.menus.tools`), so the
 * menu button to open is Tools in Hew's own language, not a menu named after the plugin.
 */
const TOOLS_MENU: Record<'en' | 'de' | 'ar', string> = { en: 'Tools', de: 'Werkzeuge', ar: 'أدوات' }
const toolsMenu = (page: Page, hew: 'en' | 'de' | 'ar'): Locator => page.getByTestId('menu-bar').getByRole('button', { name: TOOLS_MENU[hew], exact: true })

/**
 * Print from the keyboard (File's own name changes with Hew's language) and wait for its dialog, named in
 * Hew's language. A row is found by the page set's words and the plugin's name, as the dialog shows them.
 */
const PRINT_LAYOUT: Record<'en' | 'de' | 'ar', string> = { en: 'Print Layout', de: 'Drucklayout', ar: 'تخطيط الطباعة' }
async function openPrintIn(page: Page, hew: 'en' | 'de' | 'ar'): Promise<Locator> {
  await page.keyboard.press('ControlOrMeta+p')
  const dialog = page.getByRole('dialog', { name: PRINT_LAYOUT[hew] })
  await expect(dialog).toBeVisible()
  return dialog
}
const rowFor = (dialog: Locator, label: string, plugin: string): Locator =>
  dialog.locator('[data-testid^="extra-row-"]', { hasText: `${label} (${plugin})` })

/** Opens Tools with a real click and returns the plugin item by its text. */
async function pluginItem(page: Page, hew: 'en' | 'de' | 'ar', item: string): Promise<Locator> {
  await toolsMenu(page, hew).click()
  return page.getByTestId('menu-bar').getByText(item, { exact: true }).first()
}

async function setUp(page: Page): Promise<void> {
  await installFileStore(page)
  await bootWithPlugins(page)
  await installPackage(page, partLabelsPackage())
  await closeLibrary(page)
  await makeNamedParts(page, PART_NAMES)
  await watchToasts(page)
}

/** The texts a person reads in the plugin's language (`lang`) and in Hew's (`hew`), checked in one place. */
async function expectPluginTexts(page: Page, lang: 'en' | 'de', info: TestInfo, hew: 'en' | 'de' | 'ar' = lang): Promise<void> {
  const cat = lang === 'en' ? EN : DE
  const name = lang === 'en' ? PLUGIN_NAME : PLUGIN_NAME_DE
  // The plugin's items in Tools.
  await expect(toolsMenu(page, hew)).toBeVisible()
  await toolsMenu(page, hew).click()
  for (const key of ['menu.useDe', 'menu.useEn', 'menu.useHew', 'menu.openWindow', 'menu.stop']) {
    await expect(page.getByTestId('menu-bar').getByText(cat[key]!, { exact: true }).first()).toBeVisible()
  }
  await page.keyboard.press('Escape')

  // The print rows and their option labels and choices.
  const dialog = await openPrintIn(page, hew)
  const labelsRow = rowFor(dialog, cat['page.labels']!, name)
  await setChecked(dialog.getByRole('checkbox', { name: `${cat['page.labels']} (${name})` }), true)
  await expect(labelsRow).toBeVisible()
  // Start position and Height are number fields; Columns and Debug are selects (a select's name is its label).
  for (const key of ['option.start', 'option.height']) {
    await expect(labelsRow.getByLabel(cat[key]!, { exact: true })).toBeVisible()
  }
  for (const key of ['option.columns', 'option.debug']) {
    await expect(labelsRow.getByRole('combobox', { name: cat[key]!, exact: true })).toBeVisible()
  }
  const debug = labelsRow.getByRole('combobox', { name: cat['option.debug']!, exact: true })
  // The Debug choices, with "paper" added by M5-FOLLOWUP P31 (the example's own choice).
  for (const key of ['debug.none', 'debug.slow', 'debug.bad', 'debug.paper']) {
    await expect(debug.locator('option', { hasText: cat[key]! })).toHaveCount(1)
  }
  observe(info, `texts-${lang}`, { menu: name, print: cat['page.labels'] })
  await page.keyboard.press('Escape')
}

/** Step 22: Hew in English, every plugin text English. */
test('step 22: with Hew in English, the plugin name, menus, print rows, option labels and choices are English', async ({ page }, info) => {
  test.skip(isProductionShape, `${WALL_SKIP}needs the Plugins switch and an installed plugin`)
  await setUp(page)
  await setHewLanguage(page, 'en')
  await expectPluginTexts(page, 'en', info)
  await expectNoRefusalToast(page, info)
})

/** Step 23: Hew switched to German while open, no reload, the same texts are German, the menu included. */
test('step 23: switching Hew to German while open turns the same texts German, with no reload', async ({ page }, info) => {
  test.skip(isProductionShape, `${WALL_SKIP}needs the Plugins switch and an installed plugin`)
  await setUp(page)
  await setHewLanguage(page, 'en')
  await page.evaluate(() => ((window as unknown as { __noReload?: number }).__noReload = 42))
  await setHewLanguage(page, 'de')
  expect(await page.evaluate(() => (window as unknown as { __noReload?: number }).__noReload), 'no reload').toBe(42)
  await expectPluginTexts(page, 'de', info)
  await expectNoRefusalToast(page, info)
})

/** Step 24: Hew in German, "Use English" (shown in German): the plugin's texts are English; Hew stays German. */
test('step 24: Hew in German, "Use English" makes the plugin English and leaves Hew German', async ({ page }, info) => {
  test.skip(isProductionShape, `${WALL_SKIP}needs the Plugins switch and an installed plugin`)
  await setUp(page)
  await setHewLanguage(page, 'de')
  const choice = await pluginItem(page, 'de', DE['menu.useEn']!)
  await choice.click()
  // The plugin's texts are English now; Hew stays German.
  await expect(page.locator('html')).toHaveAttribute('lang', 'de')
  await expect(page.getByTestId('menu-bar').getByRole('button', { name: 'Datei' })).toBeVisible()
  await expectPluginTexts(page, 'en', info, 'de')
  await expectNoRefusalToast(page, info)
})

/** Step 25: Hew in English, "Use German": the plugin's texts are German; restart: the menu items are German before it has run. */
test('step 25: Hew in English, "Use German" makes the plugin German, and it stays German after a restart', async ({ page }, info) => {
  test.skip(isProductionShape, `${WALL_SKIP}needs the Plugins switch and an installed plugin`)
  await setUp(page)
  await setHewLanguage(page, 'en')
  await (await pluginItem(page, 'en', EN['menu.useDe']!)).click()
  await expect(page.locator('html')).toHaveAttribute('lang', 'en')
  await expectPluginTexts(page, 'de', info, 'en')

  // Restart Hew: the German menu items are there before the plugin has run.
  await page.reload()
  await page.waitForFunction(() => (window as unknown as { __hew_test?: { isReady(): boolean } }).__hew_test?.isReady() === true, null, { timeout: 90_000 })
  await expect(toolsMenu(page, 'en')).toBeVisible({ timeout: 30_000 })
  await toolsMenu(page, 'en').click()
  await expect(page.getByTestId('menu-bar').getByText(DE['menu.useEn']!, { exact: true }).first()).toBeVisible()
  await page.keyboard.press('Escape')
  await expectNoRefusalToast(page, info)
})

/** Step 26: "Use Hew's language" then the broken de.json variant: it installs, its texts are English, its console says the German catalog was ignored. */
test('step 26: a plugin whose German catalog is not an object installs, shows English, and says so in its console', async ({ page }, info) => {
  test.skip(isProductionShape, `${WALL_SKIP}needs the Plugins switch and an installed plugin`)
  await installFileStore(page)
  await bootWithPlugins(page)
  await installPackage(page, partLabelsWithBrokenGerman())
  await closeLibrary(page)
  await watchToasts(page)
  // "Use Hew's language" first, then Hew switches to German: the plugin's catalog, not Hew's, decides what it shows.
  await (await pluginItem(page, 'en', EN['menu.useHew']!)).click()
  await setHewLanguage(page, 'de')
  await expect(toolsMenu(page, 'de')).toBeVisible()
  await expect
    .poll(async () => (await logLines(page)).some((l) => /German|de\.json|catalog/i.test(l.message) && /ignored|ignor/i.test(l.message)), { timeout: 15_000 })
    .toBe(true)
  const lines = (await logLines(page)).filter((l) => /catalog/i.test(l.message)).map((l) => l.message)
  observe(info, 'broken-de-console', lines)
  await expectPluginTexts(page, 'en', info, 'de')
  await expectNoRefusalToast(page, info)
})

/** Step 27: Hew in Arabic: the plugin's texts are English and nothing is blank. */
test('step 27: Hew in Arabic leaves the plugin in English with nothing blank', async ({ page }, info) => {
  test.skip(isProductionShape, `${WALL_SKIP}needs the Plugins switch and an installed plugin`)
  await setUp(page)
  await setHewLanguage(page, 'ar')
  await expect(toolsMenu(page, 'ar')).toBeVisible()
  await toolsMenu(page, 'ar').click()
  for (const key of ['menu.useDe', 'menu.useEn', 'menu.useHew', 'menu.stop']) {
    const item = page.getByTestId('menu-bar').getByText(EN[key]!, { exact: true }).first()
    await expect(item).toBeVisible()
  }
  await page.keyboard.press('Escape')
  const dialog = await openPrintIn(page, 'ar')
  await setChecked(dialog.getByRole('checkbox', { name: `${EN['page.labels']} (${PLUGIN_NAME})` }), true)
  await expect(rowFor(dialog, EN['page.labels']!, PLUGIN_NAME)).toContainText(`${EN['page.labels']} (${PLUGIN_NAME})`)
  const blankButtons = await page.evaluate(() => [...document.querySelectorAll('[data-testid="menu-bar"] button')].filter((b) => (b.textContent ?? '').trim() === '' && (b.getAttribute('aria-label') ?? '').trim() === '').map((b) => b.outerHTML.slice(0, 240)))
  observe(info, 'blank-menu-buttons', blankButtons)
  expect(blankButtons, 'no blank menu button').toEqual([])
  await expectNoRefusalToast(page, info)
})
