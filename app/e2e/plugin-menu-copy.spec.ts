import { isMac } from './helpers/platform'
import { CLIPBOARD_ACCESS, expect, test, type Frame, type Page } from './helpers/test'
import { bootWithPlugins, closeLibrary, drawBox, installPackage, openSurface, surfacePackage, surfaceSelector, type SurfacePkg } from './helpers/pluginRealm'

/** The command key: Cmd on a Mac, Ctrl elsewhere. */
const MOD = isMac ? 'Meta' : 'Control'

/**
 * Copy in a plugin window with no text field focused (R54). The native menu
 * is stood in for by the harness hook where its event arrives (`surfaceEdit`).
 * Copy changes nothing, so a range in the window copies, and the model's
 * selection never does.
 */

test.setTimeout(120_000)
test.use(CLIPBOARD_ACCESS)

const HEW_FIELD = 'input[placeholder^="Filter outliner"]'

interface Hooks {
  surfaceEdit(command: string, clipboardText: string | null): boolean
}

const edit = (page: Page, command: string): Promise<boolean> =>
  page.evaluate((c) => (window.__hew_test as unknown as { plugins: Hooks }).plugins.surfaceEdit(c, null), command)

/** Field holding `abc`, then a Hew field, then a press on a blank part. */
async function reenterByBlank(page: Page, row: string): Promise<{ pkg: SurfacePkg; frame: Frame }> {
  await bootWithPlugins(page)
  const pkg = surfacePackage(row, { scripts: ['keys'], permissions: ['model.read', 'model.write'] })
  await installPackage(page, pkg)
  await closeLibrary(page)
  await drawBox(page)
  await page.evaluate(() => window.__hew_test!.selectAll())
  const frame = await openSurface(page, pkg)
  await frame.locator('#field').click()
  await page.keyboard.type('abc')
  await leaveAndReturn(page, pkg)
  return { pkg, frame }
}

async function leaveAndReturn(page: Page, pkg: SurfacePkg): Promise<void> {
  await page.locator(HEW_FIELD).click()
  await page.waitForTimeout(500)
  const area = (await page.locator(surfaceSelector(pkg)).boundingBox())!
  await page.mouse.click(area.x + area.width - 40, area.y + area.height - 40)
  await expect(page.locator(surfaceSelector(pkg))).toBeFocused()
  await page.waitForTimeout(500)
}

/** A contenteditable region with `editable words`, its last five characters selected. */
async function selectWords(frame: Frame, page: Page): Promise<void> {
  await frame.evaluate(() => {
    const region = document.createElement('div')
    region.id = 'region'
    region.contentEditable = 'true'
    region.textContent = 'editable words'
    document.body.append(region)
  })
  await frame.locator('#region').click()
  await page.keyboard.press('End')
  for (let i = 0; i < 5; i++) await page.keyboard.press('Shift+ArrowLeft')
}

test('menu Copy with a range kept in rich text copies it', async ({ page }) => {
  const { pkg, frame } = await reenterByBlank(page, 'copy-menu')
  await selectWords(frame, page)
  const selected = (): Promise<string> => frame.evaluate(() => getSelection()!.toString())
  expect(await selected()).toBe('words')
  const clipboard = (): Promise<string> => page.evaluate(() => navigator.clipboard.readText())
  // Control: with the region focused the same command copies.
  await page.evaluate(() => navigator.clipboard.writeText('before'))
  expect(await edit(page, 'edit-copy')).toBe(true)
  await expect.poll(clipboard).toBe('words')
  await leaveAndReturn(page, pkg)
  expect(await selected()).toBe('words')
  expect(await frame.evaluate(() => document.activeElement?.tagName)).toBe('BODY')
  await page.evaluate(() => navigator.clipboard.writeText('before'))
  await edit(page, 'edit-copy')
  await expect.poll(clipboard, { timeout: 3000 }).toBe('words')
  expect(await selected()).toBe('words')
})

test('Ctrl+C on a kept range copies it and nothing reaches Hew', async ({ page }) => {
  const { pkg, frame } = await reenterByBlank(page, 'copy-chord-range')
  await selectWords(frame, page)
  await leaveAndReturn(page, pkg)
  expect(await frame.evaluate(() => document.activeElement?.tagName)).toBe('BODY')
  await page.evaluate(() => navigator.clipboard.writeText('before'))
  await page.keyboard.press(`${MOD}+c`)
  await expect.poll(() => page.evaluate(() => navigator.clipboard.readText()), { timeout: 3000 }).toBe('words')
})

test('Ctrl+C with nothing selected leaves the clipboard unchanged', async ({ page }) => {
  const { frame } = await reenterByBlank(page, 'copy-chord-none')
  await frame.evaluate(() => getSelection()!.removeAllRanges())
  await page.evaluate(() => navigator.clipboard.writeText('before'))
  await page.keyboard.press(`${MOD}+c`)
  await page.waitForTimeout(500)
  expect(await page.evaluate(() => navigator.clipboard.readText())).toBe('before')
})
