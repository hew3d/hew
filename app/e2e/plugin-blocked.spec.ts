import { expect, test, type Page } from '@playwright/test'
import { bootWithPlugins, examplePackage, installPackage, openPlugins, type Pkg } from './helpers/pluginRealm'
import { requiresPreview } from './helpers/preview'

// Plugins are a Preview feature: they need a preview build and its switch.
requiresPreview('plugins')

/** What cannot be done is said, and a change made in another window is shown
 *  before the click or adapted to, with real events on the web. */

const CHANGED = 'This plugin changed while this was open. Choose it again.'

const choose = (page: Page, pkg: Pkg) =>
  page.locator('input[type=file][aria-label="Plugin package"]').setInputFiles({
    name: `${pkg.id}.hewplugin`,
    mimeType: 'application/octet-stream',
    buffer: pkg.buffer,
  })

const notice = (page: Page) => page.getByRole('dialog', { name: 'Library' }).getByRole('alert')
const rowOf = (page: Page, pkg: Pkg) => page.locator(`[data-plugin-row="${pkg.id}"]`)
const toggleOf = (page: Page, pkg: Pkg) => rowOf(page, pkg).getByRole('switch', { name: `Turn ${pkg.name} on or off` })

async function plugins(page: Page): Promise<void> {
  await bootWithPlugins(page)
  await openPlugins(page)
}

/** A second window over the same plugin store. */
async function otherWindow(page: Page): Promise<Page> {
  const other = await page.context().newPage()
  await plugins(other)
  return other
}

async function uninstall(page: Page, pkg: Pkg): Promise<void> {
  await rowOf(page, pkg).click()
  await page.getByRole('complementary', { name: 'Selected plugin' }).getByRole('button', { name: 'Uninstall' }).click()
  await page.getByRole('group', { name: `Uninstall ${pkg.name}?` }).getByRole('button', { name: 'Uninstall' }).click()
  await expect(rowOf(page, pkg)).toHaveCount(0)
}

test('a file that needs a missing plugin is refused at the pick, naming it', async ({ page }) => {
  await plugins(page)
  await choose(page, examplePackage('requires-dependent'))
  await expect(notice(page)).toContainText(examplePackage('requires-base').id)
  await expect(page.getByRole('dialog', { name: /^Install / })).toHaveCount(0)
})

test('a file whose command name is taken is refused at the pick, naming the command', async ({ page }) => {
  await plugins(page)
  await installPackage(page, examplePackage('collide-dotted'))
  await choose(page, examplePackage('collide-suffix'))
  await expect(notice(page)).toContainText('com.example.collide.tool.run')
  await expect(page.getByRole('dialog', { name: /^Install / })).toHaveCount(0)
})

test('a consent sheet whose plugin was installed in another window stops offering Install', async ({ page }) => {
  const pkg = examplePackage('requires-base')
  await plugins(page)
  await choose(page, pkg)
  const sheet = page.getByRole('dialog', { name: `Install ${pkg.name}?` })
  await expect(sheet.getByRole('button', { name: 'Install' })).toBeEnabled()

  const other = await otherWindow(page)
  await installPackage(other, pkg)

  await expect(sheet).toContainText(CHANGED)
  await expect(sheet.getByRole('button', { name: 'Install' })).toBeDisabled()
  await sheet.getByRole('button', { name: 'Cancel' }).click()
  await expect(sheet).toBeHidden()
  await expect(rowOf(page, pkg)).toBeVisible()
})

test('a Turn On question for a plugin removed in another window ends without an error', async ({ page }) => {
  const pkg = examplePackage('requires-base')
  await plugins(page)
  await installPackage(page, pkg)
  await toggleOf(page, pkg).click()
  await expect(toggleOf(page, pkg)).not.toBeChecked()
  await toggleOf(page, pkg).click()
  const question = page.getByRole('dialog', { name: 'Turn on this plugin?' })
  await expect(question).toBeVisible()

  const other = await otherWindow(page)
  await uninstall(other, pkg)

  await expect(rowOf(page, pkg)).toHaveCount(0)
  // The question may close by itself; answering it must not fail either.
  if (await question.isVisible()) await question.getByRole('button', { name: 'Turn On' }).click()
  await expect(question).toBeHidden()
  await expect(notice(page)).toHaveCount(0)
})
