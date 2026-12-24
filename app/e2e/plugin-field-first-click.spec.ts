import { expect, test, type Page } from '@playwright/test'
import { requiresPreview } from './helpers/preview'
import { bootWithPlugins, closeLibrary, installPackage, openSurface, surfacePackage, surfaceSelector } from './helpers/pluginRealm'

/**
 * One click on a text field in a plugin window puts the keyboard in that
 * field, wherever it was before, so what is typed next is the field's and
 * never one of Hew's shortcuts.
 */

requiresPreview('plugins')
test.setTimeout(120_000)

const HEW_FIELD = 'input[placeholder^="Filter outliner"]'

const tool = (page: Page, name: string) => page.getByRole('radio', { name, exact: true }).first()

for (const [from, leave] of [
  ['the model', async (page: Page) => page.mouse.click(300, 100)],
  ['a Hew text field', async (page: Page) => page.locator(HEW_FIELD).click()],
] as const) {
  test(`one click from ${from} puts the keyboard in a plugin window's field`, async ({ page }) => {
    await bootWithPlugins(page)
    const pkg = surfacePackage(`first-click-${from === 'the model' ? 'model' : 'field'}`, { scripts: ['keys'] })
    await installPackage(page, pkg)
    await closeLibrary(page)
    const frame = await openSurface(page, pkg)
    const field = frame.locator('#field')
    const box = (await field.boundingBox())!
    await leave(page)
    // A tool that neither key below would choose.
    await page.locator('body').evaluate(() => (document.activeElement as HTMLElement | null)?.blur())
    await page.keyboard.press('l')
    await expect(tool(page, 'Line')).toBeChecked()
    await leave(page)

    await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2)
    await expect(page.locator(surfaceSelector(pkg))).toBeFocused()
    // The word of where the press was crosses to the frame: a person's next
    // key is far behind it, a driven one need not be.
    await expect.poll(() => frame.evaluate(() => document.activeElement?.id)).toBe('field')
    await page.keyboard.type('qr')

    await page.waitForTimeout(600)
    await expect.soft(tool(page, 'Line'), 'no shortcut ran in Hew').toBeChecked()
    expect(await field.inputValue(), 'the keys reached the field').toBe('qr')
  })
}
