import { test, expect, type Page } from './helpers/test'
import { watchReload } from './helpers/evidence'
import { futureFixtureBytes } from './helpers/futureFixtures'
import { VIEW, boxesByX, clickWorld, openApp, pushPullTop, toastWith } from './helpers/futureFiles'

/**
 * Future-proof-files in the Library (docs/design/future-proof-files.md section 8, step 26): a Library
 * item saved from `tied.hew` is a normal tile, and inserting it gives boxes that edit with no warning.
 *
 * The item is saved from a plain model first, then its stored file is rewritten with the `tied.hew`
 * bytes, the same way `viewer-library.spec.ts` rewrites its item. The item sits at the top of the
 * Library, not in a folder: the folder step is not driven here.
 */

test.skip(({ browserName }) => browserName !== 'chromium', 'pointer-driven spec, chromium only')

// Each test drives real pointer events through a software-GL canvas: the default timeout is too short.
test.slow()

// Has failed once in many runs with nothing to show why, and the retry that
// Playwright traces by default passes. Keep the trace of the attempt that failed.
test.use({ trace: 'retain-on-failure' })

const NAME = 'Tied Item'
const TIED_WARNING = /features from Hew 9\.9 that this version can.t update/

/** File ▸ Save to Library…: the whole document, saved as a model named `name`. */
async function saveDocumentAs(page: Page, name: string): Promise<void> {
  await page.getByTestId('menu-bar').getByRole('button', { name: 'File', exact: true }).click()
  await page.getByTestId('menu-bar').getByText('Save to Library…', { exact: true }).first().click()
  const prompt = page.getByRole('dialog', { name: 'Save to Library' })
  await prompt.getByRole('textbox').fill(name)
  await prompt.getByRole('button', { name: 'Save', exact: true }).click()
  await expect(prompt).not.toBeVisible()
}

/** Opens the Library on its Models category; it opens on Components. */
async function openModels(page: Page): Promise<void> {
  await page.keyboard.press('Shift+L')
  const dialog = page.getByRole('dialog', { name: 'Library' })
  await expect(dialog).toBeVisible()
  await dialog.getByRole('tab', { name: /^Models/ }).click()
}

test.beforeEach(async ({ page }) => {
  await openApp(page)
})

test('step 26: a Library item saved from tied.hew is a normal tile, and inserted boxes edit with no warning', async ({ page, baseURL }, testInfo) => {
  // A plain model, saved to the Library so that there is a stored file to rewrite.
  await page.evaluate(() => {
    window.__hew_test!.drawBox([0, 0, 0], [1, 1, 0], 1)
  })
  await saveDocumentAs(page, NAME)

  // The stored file, rewritten with the tied.hew bytes.
  const tiedBytes = Array.from(futureFixtureBytes('tied'))
  await openModels(page)
  const tile = page.locator('[data-filename]').filter({ hasText: NAME }).first()
  await expect(tile).toBeVisible({ timeout: 10_000 })
  const fileName = await tile.getAttribute('data-filename')
  if (fileName === null) throw new Error('the item tile has no file name')
  await page.keyboard.press('Escape')
  await page.evaluate(
    async ([name, bytes]) => {
      let dir = await (await navigator.storage.getDirectory()).getDirectoryHandle('library')
      const parts = name.split('/')
      for (const folder of parts.slice(0, -1)) dir = await dir.getDirectoryHandle(folder)
      const file = await dir.getFileHandle(parts[parts.length - 1])
      const writable = await file.createWritable()
      await writable.write(new Uint8Array(bytes))
      await writable.close()
    },
    [fileName, tiedBytes] as [string, number[]],
  )
  // A time limit of its own, so a stuck reload is told apart from a slow test,
  // and the server is asked directly whether it is the one not answering.
  const reload = watchReload(page, testInfo)
  await reload.guard(
    () => page.reload({ timeout: 45_000 }),
    async () => {
      const answer = await fetch(baseURL!, { signal: AbortSignal.timeout(10_000) })
      return `the server answers a direct request with ${answer.status}`
    },
  )
  await page.waitForFunction(() => window.__hew_test?.isReady() === true, null, { timeout: 15_000 })
  await page.evaluate((cam) => window.__hew_test!.setCamera(cam), VIEW)

  // The tile is a normal tile: no newer-data marking and no version text.
  await openModels(page)
  // The tile is found by its stored file: the fixture's own manifest may not carry the Library name.
  const reloaded = page.locator(`[data-filename="${fileName}"]`)
  await expect(reloaded).toBeVisible({ timeout: 10_000 })
  await expect(reloaded.locator('[data-lock-state="newer"]')).toHaveCount(0)
  await expect(reloaded).not.toContainText(/Hew/)

  // Insert it into the model: the placement follows a click on the canvas.
  const dialog = page.getByRole('dialog', { name: 'Library' })
  await reloaded.click()
  await dialog.getByRole('button', { name: 'Insert', exact: true }).first().click()
  await clickWorld(page, [9, -1, 0])
  await page.waitForTimeout(300)

  const boxes = await boxesByX(page)
  // The reloaded document is empty, so the three boxes of tied.hew are the whole model.
  expect(boxes).toHaveLength(3)
  await pushPullTop(page, boxes[boxes.length - 1].id)
  await page.waitForTimeout(400)
  await expect(toastWith(page, TIED_WARNING)).toHaveCount(0)
})
