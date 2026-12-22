import { expect, test } from '@playwright/test'
import { bootWithPlugins, examplePackage, installPackage, openPlugins, waitForState } from './helpers/pluginRealm'
import { requiresPreview } from './helpers/preview'

// Plugins are a Preview feature: they need a preview build and its switch.
requiresPreview('plugins')

/** Removing a plugin another one requires, with real events on the web. */
test('uninstalling a required plugin turns its dependent off, and the dependent cannot be turned on', async ({ page }) => {
  const base = examplePackage('requires-base')
  const dependent = examplePackage('requires-dependent')
  await bootWithPlugins(page)
  await openPlugins(page)
  await installPackage(page, base)
  await installPackage(page, dependent)

  const baseRow = page.locator(`[data-plugin-row="${base.id}"]`)
  const dependentRow = page.locator(`[data-plugin-row="${dependent.id}"]`)
  const toggle = dependentRow.getByRole('switch', { name: `Turn ${dependent.name} on or off` })
  await expect(toggle).toBeChecked()

  await baseRow.click()
  await page.getByRole('complementary', { name: 'Selected plugin' }).getByRole('button', { name: 'Uninstall' }).click()
  const question = page.getByRole('group', { name: `Uninstall ${base.name}?` })
  await expect(question).toContainText(dependent.name)
  await expect(question).toContainText(/turned off/i)
  await question.getByRole('button', { name: 'Uninstall' }).click()

  await expect(baseRow).toHaveCount(0)
  await expect(toggle).not.toBeChecked()
  await expect(toggle).toBeDisabled()
  await expect(dependentRow).toContainText(`Needs ${base.name}`)

  // Installed again, the dependent can be turned on.
  await installPackage(page, base)
  await expect(toggle).toBeEnabled()
  await toggle.click()
  await page.getByRole('dialog', { name: 'Turn on this plugin?' }).getByRole('button', { name: 'Turn On' }).click()
  await expect(toggle).toBeChecked()
  await waitForState(page, dependent.id, 'enabled')
})
