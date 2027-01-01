/**
 * The hold plugin (`e2e/fixtures/hold-plugin/`): a menu command that holds
 * the document until the Release button in the plugin's window is clicked,
 * and a second that draws one box first. It exists only for tests and
 * playtests; nothing in the app's build reaches it.
 *
 * Open the window BEFORE starting a hold: Hew blocks the menu item that
 * opens it while a command runs. A hold nobody releases ends by itself
 * after 45 seconds.
 */

import { readdirSync, readFileSync, statSync } from 'node:fs'
import { dirname, join, relative, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { expect, type Page } from '@playwright/test'
import { storedZipOf as storedZip } from '../../src/plugins/storedZip'
import { bootWithPlugins, closeLibrary, installPackage, type Pkg } from './pluginRealm'

const DIR = resolve(dirname(fileURLToPath(import.meta.url)), '../fixtures/hold-plugin')

export const HOLD_ID = 'com.example.hold-test'
export const HOLD_ITEM = 'Hold the Document'
export const HOLD_WRITE_ITEM = 'Hold With a Write'
export const HOLD_PANEL_ITEM = 'Hold Test Panel'

function* filesUnder(dir: string): Generator<string> {
  for (const name of readdirSync(dir)) {
    const path = join(dir, name)
    if (statSync(path).isDirectory()) yield* filesUnder(path)
    else yield path
  }
}

export function holdPackage(): Pkg {
  const entries: Record<string, Uint8Array> = {}
  for (const file of filesUnder(DIR)) entries[relative(DIR, file).split('\\').join('/')] = readFileSync(file)
  return { buffer: Buffer.from(storedZip(entries)), id: HOLD_ID, name: 'Hold Test' }
}

/** Chooses one of the plugin's items under Tools, with real clicks. */
export async function chooseHoldItem(page: Page, item: string): Promise<void> {
  const bar = page.getByTestId('menu-bar')
  await bar.getByRole('button', { name: 'Tools', exact: true }).click()
  await bar.getByText(item, { exact: true }).click()
}

const releaseButton = (page: Page) =>
  page.frameLocator('iframe[sandbox][title="Hold Test"]').getByRole('button', { name: 'Release' })

/** Boots, installs the plugin through the Library and opens its window. */
export async function installHoldPlugin(page: Page): Promise<void> {
  await bootWithPlugins(page)
  await installPackage(page, holdPackage())
  await closeLibrary(page)
  await chooseHoldItem(page, HOLD_PANEL_ITEM)
  await expect(releaseButton(page)).toBeVisible({ timeout: 15_000 })
}

/** Clicks Release in the plugin's window: the running hold returns. */
export async function releaseHold(page: Page): Promise<void> {
  // A plugin window is inert, under a shield of Hew's, until the pointer is
  // over it, so the pointer goes there first, as a person's would.
  const box = (await page.locator('iframe[sandbox][title="Hold Test"]').boundingBox())!
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2)
  await releaseButton(page).click()
}
