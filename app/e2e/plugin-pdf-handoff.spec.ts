import { expect, test, type Locator, type Page } from '@playwright/test'
import { isProductionShape, requiresPreview, WALL_SKIP } from './helpers/preview'
import { bootWithPlugins, closeSettings, installPackage, logLines, observe } from './helpers/pluginRealm'
import { PLUGIN_NAME, expectNoRefusalToast, makeNamedParts, partLabelsPackage, toastsSeen, watchToasts } from './helpers/partLabels'
import { installFileStore, type FileStore, nextSave } from './helpers/pluginStage'

/**
 * Part Labels' PDF hand-off (M5-PLAN section 8, playtest steps 41 and 42,
 * web). The plugin's menu items "Open my PDF" and "Open a broken PDF" are
 * chosen with real clicks. On the web the hand-off is a save panel: the spec
 * records the name the panel was offered and what it wrote, and replaces the
 * panel with a cancel for the second try. Step 40 is Desktop only and stays
 * in the playtest.
 */

requiresPreview('plugins')
test.setTimeout(180_000)

const MENU_OPEN_PDF = 'Open my PDF'
const MENU_BROKEN_PDF = 'Open a broken PDF'

async function setUp(page: Page): Promise<FileStore> {
  const store = await installFileStore(page)
  await bootWithPlugins(page)
  await installPackage(page, partLabelsPackage())
  await closeSettings(page)
  await makeNamedParts(page)
  await watchToasts(page)
  return store
}

/** Chooses a plugin menu item with a real click: the example's items are under Hew's Tools menu (English here), then the item. */
async function chooseItem(page: Page, item: string): Promise<void> {
  await page.getByTestId('menu-bar').getByRole('button', { name: 'Tools', exact: true }).click()
  const row: Locator = page.getByTestId('menu-bar').getByText(item, { exact: true }).first()
  await row.click()
}

test('step 41 (web): Open my PDF offers a save panel named for the PDF, and a cancelled panel saves nothing and shows no toast', async ({ page }, info) => {
  test.skip(isProductionShape, `${WALL_SKIP}needs the Plugins switch and an installed plugin`)
  const store = await setUp(page)

  // Record the panel's suggested name; keep the test store's answer.
  await page.evaluate(() => {
    const w = window as unknown as { __offered: string[]; showSaveFilePicker: (o?: { suggestedName?: string }) => Promise<unknown> }
    w.__offered = []
    const real = w.showSaveFilePicker
    w.showSaveFilePicker = (opts) => {
      w.__offered.push(opts?.suggestedName ?? '')
      return real(opts)
    }
  })

  // The save picker answers with the name the test gives it (the store's default is the document's name).
  await nextSave(page, 'part-labels-41.pdf')
  await chooseItem(page, MENU_OPEN_PDF)
  await expect.poll(async () => store.saved.filter((n) => n.endsWith('.pdf')).length, { timeout: 30_000 }).toBe(1)
  const offered = await page.evaluate(() => (window as unknown as { __offered: string[] }).__offered)
  observe(info, 'offered-name', offered)
  expect(offered.at(-1), 'the panel is offered a name').toMatch(/\.pdf$/)
  const name = store.saved.find((n) => n.endsWith('.pdf'))!
  const bytes = store.files.get(name)!
  expect(String.fromCharCode(...bytes.slice(0, 5))).toBe('%PDF-')

  // A second try, cancelled at the panel: nothing is saved, and no toast.
  await page.evaluate(() => {
    ;(window as unknown as { showSaveFilePicker: () => Promise<never> }).showSaveFilePicker = async () => {
      throw new DOMException('The user aborted a request.', 'AbortError')
    }
  })
  const before = store.saved.length
  await chooseItem(page, MENU_OPEN_PDF)
  await page.waitForTimeout(1_000)
  expect(store.saved.length, 'nothing saved on cancel').toBe(before)
  expect(await toastsSeen(page), 'no toast on cancel').toEqual([])
  await expectNoRefusalToast(page, info)
})

test('step 42: Open a broken PDF opens nothing, logs not_a_pdf in the plugin console, and shows no toast', async ({ page }, info) => {
  test.skip(isProductionShape, `${WALL_SKIP}needs the Plugins switch and an installed plugin`)
  const store = await setUp(page)
  const before = store.saved.length
  await chooseItem(page, MENU_BROKEN_PDF)
  await expect
    .poll(async () => (await logLines(page)).some((l) => /not_a_pdf/.test(l.message)), { timeout: 15_000 })
    .toBe(true)
  const lines = (await logLines(page)).filter((l) => /not_a_pdf/.test(l.message)).map((l) => l.message)
  observe(info, 'not-a-pdf-console', lines)
  expect(store.saved.length, 'nothing is written').toBe(before)
  expect(await toastsSeen(page), 'no toast').toEqual([])
  await expectNoRefusalToast(page, info)
})
