import { test, expect, type Page } from '@playwright/test'
import {
  boxesByX,
  boundsOf,
  chooseEdit,
  clickWorld,
  newerBar,
  newerPadlocks,
  openApp,
  openFixture,
  outlinerRow,
  pagePoint,
  pushPullTop,
  toastWith,
  toggleOutlinerHidden,
  titleIsDirty,
  type V3,
} from './helpers/futureFiles'

/**
 * Future-proof-files, read-only data from a newer Hew (docs/design/future-proof-files.md section 8,
 * steps 10 to 16 and 18). A `readonly` box is shown, and its padlock says why; an edit that would
 * change it is refused with the release it needs. Every action is a real mouse, keyboard or menu event.
 *
 * `readonly.hew` holds: a loose read-only box at x 0 to 1; a group of a read-only box (x 2 to 3) and a
 * plain box (x 4 to 5); a plain box at x 6 to 7. `readonly-def.hew` holds a read-only component placed
 * three times, at x 0, 3 and 6.
 */

test.skip(({ browserName }) => browserName !== 'chromium', 'pointer-driven spec, chromium only')

// Each test drives real pointer events through a software-GL canvas: the default timeout is too short.
test.slow()

const REFUSED = /This needs Hew 9\.9 or later to change/
const LEFT_BEHIND = /1 item needs Hew 9\.9 and was left where it is/

/** The top-face centre of the box or instance that spans x from `x0` to `x0 + 1`. */
function topCentre(x0: number): V3 {
  return [x0 + 0.5, 0.5, 1]
}

/** Selects the object whose top face is at `w`, with a real click. */
async function select(page: Page, w: V3): Promise<void> {
  await clickWorld(page, w)
  await page.waitForTimeout(150)
}

/** Move tool, then a real click on the object at `from`: the pick is what a read-only box refuses. */
async function moveTool(page: Page, from: V3): Promise<void> {
  await page.keyboard.press('m')
  await clickWorld(page, from)
  await page.waitForTimeout(150)
}

test.beforeEach(async ({ page }) => {
  // Copies are independent boxes here; the linked-copies default would make the paste an instance.
  await page.addInitScript(() => localStorage.setItem('hew.settings.copiesLinked', 'false'))
  await openApp(page)
})

test('step 10: a read-only box is marked in the bar, the Outliner, Object Info and the Edit menu', async ({ page }) => {
  expect(await openFixture(page, 'readonly')).toBe(true)
  await expect(newerBar(page)).toContainText('2 items need Hew 9.9 to edit')

  const padlock = newerPadlocks(page).first()
  await expect(padlock).toBeVisible()
  await expect(padlock).toHaveAttribute('title', 'From Hew 9.9')

  await select(page, topCentre(0))
  await expect(page.getByText('From Hew 9.9. Read-only in this version.', { exact: true })).toBeVisible()
  await expect(page.getByTestId('object-info-locked').getByRole('checkbox')).toBeDisabled()

  // Edit ▸ Lock is greyed: its row shows the default cursor, where an enabled row shows a pointer.
  await page.getByTestId('menu-bar').getByRole('button', { name: /^edit$/i }).click()
  await expect(page.getByText('Lock', { exact: true }).first()).toHaveCSS('cursor', 'default')
  await page.keyboard.press('Escape')
})

test('step 11: Move on the loose read-only box is refused, with no Unlock button', async ({ page }) => {
  expect(await openFixture(page, 'readonly')).toBe(true)
  const id = (await boxesByX(page))[0].id
  const before = await boundsOf(page, id)

  await moveTool(page, topCentre(0))
  await expect(toastWith(page, REFUSED)).toBeVisible()
  await expect(page.locator('[data-toast-action]', { hasText: 'Unlock' })).toHaveCount(0)
  expect(await boundsOf(page, id)).toEqual(before)
})

test('step 11: Push/Pull on the loose read-only box is refused, with no Unlock button', async ({ page }) => {
  expect(await openFixture(page, 'readonly')).toBe(true)
  const id = (await boxesByX(page))[0].id
  const before = await boundsOf(page, id)

  // Push/Pull armed, then a real click on the top face: the click is what the tool refuses.
  await page.getByRole('radio', { name: 'Push/Pull' }).click()
  await clickWorld(page, topCentre(0))
  await expect(toastWith(page, REFUSED)).toBeVisible()
  await expect(page.locator('[data-toast-action]', { hasText: 'Unlock' })).toHaveCount(0)
  expect(await boundsOf(page, id)).toEqual(before)
})

test('step 11: the read-only box cannot be renamed in Object Info', async ({ page }) => {
  expect(await openFixture(page, 'readonly')).toBe(true)
  await select(page, topCentre(0))
  const name = page.getByText('Name', { exact: true }).last().locator('xpath=following-sibling::input[1]')
  await expect(name).toHaveAttribute('readonly', '')
})

test('step 13: hiding and showing the loose read-only box is allowed', async ({ page }) => {
  expect(await openFixture(page, 'readonly')).toBe(true)
  const id = (await boxesByX(page))[0].id
  await toggleOutlinerHidden(page, 'Object 1')
  await expect.poll(() => page.evaluate((i) => window.__hew_test!.isNodeHidden({ kind: 'object', id: i }), id)).toBe(true)
  await toggleOutlinerHidden(page, 'Object 1')
  await expect.poll(() => page.evaluate((i) => window.__hew_test!.isNodeHidden({ kind: 'object', id: i }), id)).toBe(false)
  await expect(toastWith(page, REFUSED)).toHaveCount(0)
})

test('step 14: a copy of the loose read-only box can be push/pulled', async ({ page }) => {
  expect(await openFixture(page, 'readonly')).toBe(true)
  const before = (await boxesByX(page)).map((b) => b.id)
  await select(page, topCentre(0))
  await page.keyboard.press('ControlOrMeta+c')
  await expect(page.getByText('Copied 1 object', { exact: false })).toBeVisible()
  await page.keyboard.press('ControlOrMeta+v')
  await expect(page.getByText('Click to place', { exact: false })).toBeVisible()
  await clickWorld(page, [3, -3, 0])
  await expect.poll(async () => (await boxesByX(page)).length).toBe(before.length + 1)
  const copy = (await boxesByX(page)).find((b) => !before.includes(b.id))!

  await pushPullTop(page, copy.id)
  await expect(toastWith(page, REFUSED)).toHaveCount(0)
  expect(await titleIsDirty(page)).toBe(true)
  const moved = await boundsOf(page, copy.id)
  expect(moved[5]).toBeGreaterThan(1)
})

test('step 15: cutting the loose read-only box with a plain box leaves it in place, with the left-behind message', async ({ page }) => {
  expect(await openFixture(page, 'readonly')).toBe(true)
  const boxes = await boxesByX(page)
  const before = await boundsOf(page, boxes[0].id)
  await select(page, topCentre(0))
  // Shift-click the plain box at x 6 to add it to the selection.
  await page.keyboard.down('Shift')
  await clickWorld(page, topCentre(6))
  await page.keyboard.up('Shift')
  await expect.poll(() => page.evaluate(() => window.__hew_test!.getSelection().length)).toBe(2)
  await page.keyboard.press('ControlOrMeta+x')
  await expect(toastWith(page, LEFT_BEHIND)).toBeVisible()
  await expect.poll(() => page.evaluate(() => window.__hew_test!.getObjectCount())).toBe(3)
  expect(await boundsOf(page, boxes[0].id)).toEqual(before)
})

test('step 16: deleting the loose read-only box and undoing it brings it back, still read-only', async ({ page }) => {
  expect(await openFixture(page, 'readonly')).toBe(true)
  const id = (await boxesByX(page))[0].id
  await select(page, topCentre(0))
  await chooseEdit(page, 'Delete')
  await expect.poll(() => page.evaluate(() => window.__hew_test!.getObjectCount())).toBe(3)

  await page.keyboard.press('ControlOrMeta+z')
  await expect.poll(() => page.evaluate(() => window.__hew_test!.getObjectCount())).toBe(4)
  expect(await page.evaluate((i) => window.__hew_test!.getObjectIds().includes(i), id)).toBe(true)
  await expect(newerBar(page)).toContainText('2 items need Hew 9.9 to edit')
  await expect(newerPadlocks(page).first()).toBeVisible()
})

test('step 18: a read-only component: instances move, copy and delete; entering one is refused', async ({ page }) => {
  expect(await openFixture(page, 'readonly-def')).toBe(true)
  await expect(newerBar(page)).toContainText('Hew 9.9')

  // Move the instance at x 3.
  await moveTool(page, topCentre(3))
  await expect(toastWith(page, REFUSED)).toHaveCount(0)

  // Copy and delete the instance at x 6.
  await select(page, topCentre(6))
  await page.keyboard.press('ControlOrMeta+c')
  await page.keyboard.press('ControlOrMeta+v')
  await page.keyboard.press('Escape')
  await select(page, topCentre(6))
  await chooseEdit(page, 'Delete')
  await expect(toastWith(page, REFUSED)).toHaveCount(0)

  // Entering the instance at x 0 by double-click is refused.
  const p = await pagePoint(page, topCentre(0))
  await page.mouse.dblclick(p.x, p.y)
  await expect(toastWith(page, REFUSED)).toBeVisible()
})
