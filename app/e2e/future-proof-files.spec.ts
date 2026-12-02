import { test, expect } from '@playwright/test'
import { boundsOf, boxesByX, clickWorld, newerBar, openApp, openFixture, outlinerRow, pagePoint, pushPullTop, toastWith, titleIsDirty, toggleOutlinerHidden } from './helpers/futureFiles'

/**
 * Future-proof-files, opening and editing a file from a newer Hew (docs/design/future-proof-files.md
 * section 8, steps 2, 5, 8, 19, 21, 22 and 23). The fixtures come from the kernel test kit
 * (`helpers/futureFixtures.ts`). Every edit is a real mouse, keyboard or menu event.
 *
 * The web build is the only one under test here: the steps that inspect a saved file (3, 4, 6, 7, 9)
 * and the Desktop-only steps are the acceptance playtest's (W11).
 */

test.skip(({ browserName }) => browserName !== 'chromium', 'pointer-driven spec, chromium only')

// Each test drives real pointer events through a software-GL canvas: the default timeout is too short.
test.slow()

const TIED_WARNING = /features from Hew 9\.9 that this version can.t update/

test.beforeEach(async ({ page }) => {
  await openApp(page)
})

test('step 2: keep.hew shows the bar with the release, and the document is not marked unsaved', async ({ page }) => {
  expect(await openFixture(page, 'keep')).toBe(true)
  await expect(newerBar(page)).toContainText('This file has features from a newer Hew (9.9).')
  expect(await titleIsDirty(page)).toBe(false)
})

test('step 5: the first push/pull of a tied box warns once; the second box is silent', async ({ page }) => {
  expect(await openFixture(page, 'tied')).toBe(true)
  const boxes = await boxesByX(page)
  expect(boxes).toHaveLength(3)

  await pushPullTop(page, boxes[0].id)
  await expect(toastWith(page, TIED_WARNING)).toHaveCount(1)

  await pushPullTop(page, boxes[1].id)
  // Give a second toast the chance to appear before counting.
  await page.waitForTimeout(400)
  await expect(toastWith(page, TIED_WARNING)).toHaveCount(1)
})

test('step 8: renaming and hiding tied boxes shows no warning', async ({ page }) => {
  expect(await openFixture(page, 'tied')).toBe(true)
  const boxes = await boxesByX(page)

  // Select box 1 with a real click on its top face, then rename it in Object Info's Name field.
  const b1 = await boundsOf(page, boxes[0].id)
  await clickWorld(page, [(b1[0] + b1[3]) / 2, (b1[1] + b1[4]) / 2, b1[5]])
  const name = page.getByText('Name', { exact: true }).last().locator('xpath=following-sibling::input[1]')
  await name.click()
  await name.fill('Renamed box')
  await name.press('Enter')
  await expect(outlinerRow(page, 'Renamed box')).toBeVisible()

  // Hide box 2 with its eye button.
  await toggleOutlinerHidden(page, 'Object 2')
  await expect.poll(() => page.evaluate((id) => window.__hew_test!.isNodeHidden({ kind: 'object', id }), boxes[1].id)).toBe(true)

  await page.waitForTimeout(400)
  await expect(toastWith(page, TIED_WARNING)).toHaveCount(0)
})

test('step 19: approximate data is named in the bar and in Object Info', async ({ page }) => {
  expect(await openFixture(page, 'approx')).toBe(true)
  await expect(newerBar(page)).toContainText('Some are shown approximately.')

  const boxes = await boxesByX(page)
  for (const box of boxes) {
    const b = await page.evaluate((id) => window.__hew_test!.getObjectBounds(id), box.id)
    const p = await pagePoint(page, [(b[0] + b[3]) / 2, (b[1] + b[4]) / 2, b[5]])
    await page.mouse.move(p.x, p.y)
    await page.mouse.down()
    await page.mouse.up()
    await expect(page.getByText('Shown approximately.', { exact: true })).toBeVisible()
  }
})

test('step 21: unclaimed data reads "from a newer Hew" with no version', async ({ page }) => {
  expect(await openFixture(page, 'unclaimed')).toBe(true)
  await expect(newerBar(page)).toContainText('This file has features from a newer Hew. What this version')
  await expect(newerBar(page)).not.toContainText(/Hew \(|\(\d/)
})

test('step 22: a container this build cannot read is refused with the release, and the open document stays', async ({ page }) => {
  expect(await openFixture(page, 'keep')).toBe(true)
  expect(await page.evaluate(() => window.__hew_test!.getObjectCount())).toBe(2)

  expect(await openFixture(page, 'container-35')).toBe(false)
  const refusal = toastWith(page, 'This file needs Hew 9.9.0 or later')
  await expect(refusal).toBeVisible()
  await expect(page.getByTestId('toast').filter({ hasText: /damaged/i })).toHaveCount(0)

  // The previous document is still open, with its boxes and its bar.
  expect(await page.evaluate(() => window.__hew_test!.getObjectCount())).toBe(2)
  await expect(newerBar(page)).toContainText('This file has features from a newer Hew (9.9).')
})

test('step 23: a geometry buffer from a newer version gets the version wording, not "damaged"', async ({ page }) => {
  expect(await openFixture(page, 'geometry-13')).toBe(false)
  await expect(toastWith(page, /needs a newer version of Hew/)).toBeVisible()
  await expect(page.getByTestId('toast').filter({ hasText: /damaged/i })).toHaveCount(0)
})
