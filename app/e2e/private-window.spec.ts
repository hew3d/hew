// The default context is a private window: no profile directory. Keeping a
// thing must still work there, for as long as the page lives. (Every other
// storage spec gives WebKit a profile, through helpers/test.)
import { expect, test } from '@playwright/test'
import { requiresPreview } from './helpers/preview'
import { bootWithPlugins, examplePackage, installPackage } from './helpers/pluginRealm'

declare global {
  interface Window {
    __hew_test?: import('../src/test/harness').HewTestHarness
  }
}

test('a private window saves to the library and reads the item back', async ({ page }) => {
  await page.goto('/')
  await page.waitForFunction(() => window.__hew_test?.isReady() === true, null, { timeout: 15_000 })
  await page.evaluate(() => {
    const h = window.__hew_test!
    const box = h.drawBox([0, 0, 0], [1, 1, 0], 1)
    h.selectNodes([{ kind: 'object', id: box }])
  })
  await page.getByRole('button', { name: 'Save to Library' }).click()
  const prompt = page.getByRole('dialog', { name: 'Save to Library' })
  await prompt.getByRole('textbox').fill('Private Box')
  await prompt.getByRole('button', { name: 'Save', exact: true }).click()
  await expect(prompt).not.toBeVisible()

  await page.keyboard.press('Shift+L')
  const dialog = page.getByRole('dialog', { name: 'Library' })
  await dialog.getByText('Private Box').first().click()
  await expect(dialog.getByRole('button', { name: 'Download…' })).toBeVisible()
})

test.describe('plugins', () => {
  requiresPreview('plugins')

  test('a private window installs a plugin', async ({ page }) => {
    await bootWithPlugins(page)
    await installPackage(page, examplePackage('hello'))
  })
})
