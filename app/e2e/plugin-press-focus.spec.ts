import { expect, test, type Page } from '@playwright/test'
import { requiresPreview } from './helpers/preview'
import {
  bootWithPlugins,
  closeLibrary,
  crashInfo,
  installPackage,
  logLines,
  openSurface,
  states,
  surfacePackage,
  surfaceSelector,
  type SurfacePkg,
} from './helpers/pluginRealm'

/**
 * The press Hew takes from a plugin window while a Hew field has the
 * keyboard gives the text field under it the focus: against a page that
 * replaces what a hit test and a focus could go through, with nothing that
 * takes text under it, and over and over.
 */

requiresPreview('plugins')
test.setTimeout(180_000)

const PAGE = `
window.report = { loaded: true }
window.pressed = []
for (const type of ['pointerdown', 'mousedown', 'click']) addEventListener(type, () => window.pressed.push(type), true)
`

/** Replaces each name the press could be looked up through, after the boot
 *  script has taken its own. A call to a replacement is recorded. */
const HOSTILE = `
window.called = []
const trap = (name) => function () { window.called.push(name); throw new Error(name) }
const put = (owner, name, descriptor) => { try { Object.defineProperty(owner, name, { configurable: true, ...descriptor }) } catch {} }
put(Document.prototype, 'elementFromPoint', { value: trap('elementFromPoint') })
put(document, 'elementFromPoint', { value: trap('document.elementFromPoint') })
put(ShadowRoot.prototype, 'elementFromPoint', { value: trap('root.elementFromPoint') })
put(Element.prototype, 'shadowRoot', { get: trap('shadowRoot') })
put(ShadowRoot.prototype, 'host', { get: trap('host') })
put(HTMLLabelElement.prototype, 'control', { get: trap('control') })
for (const name of ['x', 'y', 'open', 't']) put(Object.prototype, name, { get: trap('Object.' + name), set: trap('set Object.' + name) })
for (const name of ['preventScroll', 'focusVisible']) put(Object.prototype, name, { get: trap('Object.' + name) })
document.getElementById('field').focus = trap('field.focus')
`

const HEW_FIELD = 'input[placeholder^="Filter outliner"]'

async function open(page: Page, row: string, script: string): Promise<SurfacePkg> {
  await bootWithPlugins(page)
  const pkg = surfacePackage(row, { files: { 'ui/page.js': script } })
  await installPackage(page, pkg)
  await closeLibrary(page)
  return pkg
}

const running = async (page: Page, pkg: SurfacePkg): Promise<void> => {
  expect((await states(page))[pkg.id]).toBe('activated')
  expect(await crashInfo(page, pkg)).toBeNull()
  expect((await logLines(page)).map((l) => l.message).filter((m) => m.includes('took the keyboard'))).toEqual([])
}

test('a page that replaces the hit test and focus changes nothing about the first press', async ({ page }) => {
  const pkg = await open(page, 'press-hostile', PAGE + HOSTILE)
  const frame = await openSurface(page, pkg)
  const box = (await frame.locator('#field').boundingBox())!
  await page.locator(HEW_FIELD).click()
  await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2)
  await expect(page.locator(surfaceSelector(pkg))).toBeFocused()
  await expect.poll(() => frame.evaluate(() => document.activeElement?.id)).toBe('field')
  await page.keyboard.type('qr')
  await expect.poll(() => frame.locator('#field').inputValue()).toBe('qr')
  const seen = await frame.evaluate(() => {
    const w = window as unknown as { called: string[]; pressed: string[] }
    return { called: w.called, pressed: w.pressed }
  })
  expect(seen).toEqual({ called: [], pressed: [] })
  await running(page, pkg)
})

test('with nothing that takes text under it the first press focuses nothing in the page', async ({ page }) => {
  const pkg = await open(page, 'press-blank', PAGE)
  const frame = await openSurface(page, pkg)
  const area = (await page.locator(surfaceSelector(pkg)).boundingBox())!
  await page.locator(HEW_FIELD).click()
  await page.mouse.click(area.x + area.width - 40, area.y + area.height - 40)
  await expect(page.locator(surfaceSelector(pkg))).toBeFocused()
  await page.waitForTimeout(500)
  expect(await frame.evaluate(() => document.activeElement?.tagName)).toBe('BODY')
  await running(page, pkg)
})

test('ten first presses into a field, each from a Hew field, count nothing against the plugin', async ({ page }) => {
  const pkg = await open(page, 'press-repeat', PAGE)
  const frame = await openSurface(page, pkg)
  const field = frame.locator('#field')
  const box = (await field.boundingBox())!
  const hew = page.locator(HEW_FIELD)
  for (let i = 0; i < 10; i++) {
    await hew.click()
    await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2)
    await expect(page.locator(surfaceSelector(pkg))).toBeFocused()
    // The word of where the press was crosses to the frame: a person's next
    // key is far behind it, a driven one need not be.
    await expect.poll(() => frame.evaluate(() => document.activeElement?.id)).toBe('field')
    await page.keyboard.type('a')
    await expect.poll(() => field.inputValue()).toBe('a'.repeat(i + 1))
  }
  await expect(hew).toHaveValue('')
  await running(page, pkg)
})

test('a press on a checkbox from a Hew field leaves it for the second press', async ({ page }) => {
  const pkg = await open(page, 'press-checkbox', PAGE)
  const frame = await openSurface(page, pkg)
  await frame.evaluate(() => {
    const box = document.createElement('input')
    box.type = 'checkbox'
    box.id = 'box'
    box.style.cssText = 'position:fixed;left:10px;bottom:10px;width:20px;height:20px'
    document.body.append(box)
  })
  const box = frame.locator('#box')
  const at = (await box.boundingBox())!
  const press = () => page.mouse.click(at.x + at.width / 2, at.y + at.height / 2)
  await page.locator(HEW_FIELD).click()
  await press()
  await expect(page.locator(surfaceSelector(pkg))).toBeFocused()
  await page.waitForTimeout(500)
  expect(await frame.evaluate(() => document.activeElement?.tagName)).toBe('BODY')
  await page.keyboard.press('Space')
  expect(await box.isChecked()).toBe(false)
  await press()
  await expect.poll(() => box.isChecked()).toBe(true)
  await running(page, pkg)
})
