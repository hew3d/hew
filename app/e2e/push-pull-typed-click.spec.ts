import { test, expect, type Page } from '@playwright/test'

declare global {
  interface Window {
    __hew_test?: import('../src/test/harness').HewTestHarness
  }
}

/**
 * While a number is typed in Push/Pull, a mouse CLICK commits the TYPED
 * value exactly like Enter (the ghost shows the typed depth). A through
 * depth that is typed is blocked (red before the click, the click does
 * nothing, no toast, no history), whatever depth the pointer is at. After a
 * commit, a typed through depth in the retype window is blocked before
 * Enter with the same reason; a double-click repeats once.
 *
 * Driven with REAL mouse and key events. Scenes are built through the
 * harness; the gestures are the test.
 */

const CAMERA = {
  position: [1, -3.6, 3.4] as [number, number, number],
  target: [1, 1, 0.6] as [number, number, number],
  up: [0, 0, 1] as [number, number, number],
  fovDeg: 45,
}

// The exact sentence is pinned in touching-holes-blocked.spec.ts; here the
// shared tail of the old and new wording tells "the reason is shown".
const REASON = /push less than the full thickness\./i
const OLD_TOAST = /run into the object's other geometry/

type V3 = [number, number, number]

async function setup(page: Page): Promise<{ object: string; lastError0: string | null }> {
  await page.goto('/')
  await page.waitForFunction(() => window.__hew_test?.isReady() === true, null, { timeout: 15_000 })
  const object = await page.evaluate((cam) => {
    const h = window.__hew_test!
    const box = h.drawBox([0, 0, 0], [2, 2, 0], 1)
    const topAt = (x: number, y: number) => h.pickFace([x, y, 5], [0, 0, -1])!
    // Two 24-gon circles of radius 0.3 sharing the rim point (0.9, 1).
    const a = h.imprintCircleOnFace(box, topAt(1.9, 1.9).face, [0.6, 1, 1], 0.3, 24)
    h.imprintCircleOnFace(box, topAt(1.9, 1.9).face, [1.2, 1, 1], 0.3, 24)
    // The first tunnel, through the whole box.
    h.pushPull(box, a, -1)
    h.setCamera(cam)
    return box
  }, CAMERA)
  await page.waitForTimeout(250)
  // Precondition: the kernel really refuses the second disc's through push
  // here (so a green run below is the new block, not an easy scene).
  const refused = await page.evaluate(() => {
    const h = window.__hew_test!
    const hit = h.pickFace([1.2, 1, 5], [0, 0, -1])!
    try {
      h.pushPull(hit.object, hit.face, -1)
      return false
    } catch {
      return true
    }
  })
  expect(refused, 'the second touching disc cannot be pushed through today').toBe(true)
  // The precondition's own refusal stays in the harness's lastError (only
  // another harness call clears it; tool commits do not go through it), so
  // the gestures below assert lastError is UNCHANGED from this baseline.
  const lastError0 = await page.evaluate(() => window.__hew_test!.getLastError())
  return { object, lastError0 }
}

async function pagePoint(page: Page, w: V3): Promise<{ x: number; y: number }> {
  const box = await page.locator('canvas').first().boundingBox()
  if (box === null) throw new Error('no canvas')
  const p = await page.evaluate((w) => window.__hew_test!.worldToScreen(w), w)
  if (p.behind) throw new Error(`world point ${w.join(',')} is behind the camera`)
  return { x: box.x + p.x, y: box.y + p.y }
}

/** Hover in from a few pixels off, then press on the second disc's center. */
async function press(page: Page, w: V3): Promise<void> {
  const p = await pagePoint(page, w)
  await page.mouse.move(p.x - 4, p.y + 3)
  await page.waitForTimeout(60)
  await page.mouse.move(p.x, p.y)
  await page.waitForTimeout(150)
  await page.mouse.down()
}

async function dragTo(page: Page, w: V3): Promise<void> {
  const p = await pagePoint(page, w)
  await page.mouse.move(p.x, p.y, { steps: 14 })
  await page.waitForTimeout(150)
}


const DISC: V3 = [1.2, 1, 1]
const FAR_SIDE: V3 = [1.2, 1, -0.2] // a through depth
const POCKET: V3 = [1.2, 1, 0.5] // half the thickness

async function undoDepth(page: Page): Promise<number> {
  return page.evaluate(() => window.__hew_test!.getUndoDepth())
}
const hashOf = (page: Page) => page.evaluate(() => window.__hew_test!.getModelStateHash())
const lastError = (page: Page) => page.evaluate(() => window.__hew_test!.getLastError())

async function click(page: Page): Promise<void> {
  await page.mouse.down()
  await page.mouse.up()
  await page.waitForTimeout(250)
}

/** Press on `w` and release: the drag is open (click-click mode). */
async function openDrag(page: Page, w: V3): Promise<void> {
  await press(page, w)
  await page.mouse.up()
}

/** A plain scene with no holes: two 1 m boxes side by side. */
async function plainScene(page: Page): Promise<{ a: string; b: string }> {
  await page.goto('/')
  await page.waitForFunction(() => window.__hew_test?.isReady() === true, null, { timeout: 15_000 })
  const ids = await page.evaluate(() => {
    const h = window.__hew_test!
    const a = h.drawBox([0, 0, 0], [1, 1, 0], 1)
    const b = h.drawBox([1.5, 0, 0], [2.5, 1, 0], 1)
    h.setCamera({ position: [1.25, -4.5, 3.6], target: [1.25, 0.5, 0.6], up: [0, 0, 1], fovDeg: 45 })
    return { a, b }
  })
  await page.waitForTimeout(250)
  return ids
}
const boundsOf = (page: Page, id: string) => page.evaluate((id) => window.__hew_test!.getObjectBounds(id), id)

test.describe('a click commits the typed value, like Enter (touching discs)', () => {
  test('(i) typed pocket depth, pointer at a through depth: the click commits the typed pocket, as Enter does', async ({ page }) => {
    const { lastError0 } = await setup(page)
    await page.getByRole('radio', { name: 'Push/Pull' }).click()
    const depth0 = await undoDepth(page)
    const hash0 = await hashOf(page)

    await openDrag(page, DISC)
    await dragTo(page, FAR_SIDE) // the pointer is past the far side: blocked
    await expect(page.getByText(REASON).first()).toBeVisible()
    await page.keyboard.type('0.5') // typed 0.5 m inward: a pocket
    await expect(page.getByText(REASON)).toHaveCount(0) // the cue judges the typed depth
    await click(page)
    expect(await undoDepth(page)).toBe(depth0 + 1)
    expect(await lastError(page)).toBe(lastError0)
    await expect(page.getByText(REASON)).toHaveCount(0)
    await expect(page.getByText(OLD_TOAST)).toHaveCount(0)
    const viaClick = await hashOf(page)
    expect(viaClick).not.toBe(hash0)

    // The same push typed with Enter lands on the identical model.
    await page.evaluate(() => window.__hew_test!.undo())
    expect(await hashOf(page)).toBe(hash0)
    await page.keyboard.press('Escape')
    await openDrag(page, DISC)
    await dragTo(page, FAR_SIDE)
    await page.keyboard.type('0.5')
    await page.keyboard.press('Enter')
    await page.waitForTimeout(250)
    expect(await hashOf(page)).toBe(viaClick)
  })

  test('(ii) typed through depth, pointer at a pocket depth: red before the click, the click and Enter commit nothing', async ({ page }) => {
    const { lastError0 } = await setup(page)
    await page.getByRole('radio', { name: 'Push/Pull' }).click()
    const depth0 = await undoDepth(page)
    const hash0 = await hashOf(page)

    await openDrag(page, DISC)
    await dragTo(page, POCKET) // the pointer's own depth is a fine pocket
    await expect(page.getByText(REASON)).toHaveCount(0)
    await page.keyboard.type('2') // typed 2 m inward: through, blocked
    await expect(page.getByText(REASON).first()).toBeVisible()
    await click(page) // must NOT commit the pointer's 0.5 m pocket
    expect(await undoDepth(page)).toBe(depth0)
    expect(await hashOf(page)).toBe(hash0)
    expect(await lastError(page)).toBe(lastError0)
    await expect(page.getByText(OLD_TOAST)).toHaveCount(0)
    await expect(page.getByText(REASON).first()).toBeVisible() // still blocked, drag open
    await page.keyboard.press('Enter')
    await page.waitForTimeout(250)
    expect(await undoDepth(page)).toBe(depth0)
    expect(await hashOf(page)).toBe(hash0)
    await expect(page.getByText(OLD_TOAST)).toHaveCount(0)
    await expect(page.getByText(REASON).first()).toBeVisible()
    await page.keyboard.press('Escape')
  })
})

test.describe('a click commits the typed value, like Enter (an ordinary face)', () => {
  const TOP_A: V3 = [0.5, 0.5, 1]
  const ELSEWHERE: V3 = [0.5, 0.5, 0.5] // half a meter in

  test('(iii) typed 50 mm, pointer elsewhere: the click commits 50 mm', async ({ page }) => {
    const { a } = await plainScene(page)
    await page.getByRole('radio', { name: 'Push/Pull' }).click()
    const depth0 = await undoDepth(page)
    await openDrag(page, TOP_A)
    await dragTo(page, ELSEWHERE)
    await page.keyboard.type('50mm')
    await click(page)
    expect(await undoDepth(page)).toBe(depth0 + 1)
    const bounds = await boundsOf(page, a)
    expect(bounds![5]).toBeCloseTo(0.95, 3)
  })

  test('nothing typed: the click commits the pointer depth, as before', async ({ page }) => {
    const { a } = await plainScene(page)
    await page.getByRole('radio', { name: 'Push/Pull' }).click()
    const depth0 = await undoDepth(page)
    await openDrag(page, TOP_A)
    await dragTo(page, ELSEWHERE)
    await click(page)
    expect(await undoDepth(page)).toBe(depth0 + 1)
    const bounds = await boundsOf(page, a)
    expect(bounds![5]).toBeGreaterThan(0.45)
    expect(bounds![5]).toBeLessThan(0.55)
  })

  test('a double-click repeats the last distance once: one history entry for the repeat', async ({ page }) => {
    const { a, b } = await plainScene(page)
    await page.getByRole('radio', { name: 'Push/Pull' }).click()
    const depth0 = await undoDepth(page)
    await openDrag(page, TOP_A)
    await dragTo(page, [0.5, 0.5, 0.8])
    await page.keyboard.type('0.2')
    await click(page)
    expect(await undoDepth(page)).toBe(depth0 + 1)
    expect((await boundsOf(page, a))![5]).toBeCloseTo(0.8, 3)

    const p = await pagePoint(page, [2, 0.5, 1])
    await page.mouse.move(p.x - 4, p.y + 3)
    await page.waitForTimeout(60)
    await page.mouse.move(p.x, p.y)
    await page.waitForTimeout(150)
    await page.mouse.dblclick(p.x, p.y)
    await page.waitForTimeout(300)
    expect(await undoDepth(page)).toBe(depth0 + 2) // one entry, not two
    expect((await boundsOf(page, b))![5]).toBeCloseTo(0.8, 3)
    await expect(page.getByText(OLD_TOAST)).toHaveCount(0)
  })
})

test.describe('the retype window judges the typed depth before Enter', () => {
  test('after a pocket commit, a typed through depth is blocked before Enter: red, the reason, no toast; Enter changes nothing', async ({ page }) => {
    const { lastError0 } = await setup(page)
    await page.getByRole('radio', { name: 'Push/Pull' }).click()
    const depth0 = await undoDepth(page)

    await openDrag(page, DISC)
    await dragTo(page, POCKET)
    await click(page) // the pocket commits
    expect(await undoDepth(page)).toBe(depth0 + 1)
    const afterPocket = await hashOf(page)

    await page.keyboard.type('1') // the through depth, retyped
    await expect(page.getByText(REASON).first()).toBeVisible() // before Enter
    await page.keyboard.press('Enter')
    await page.waitForTimeout(300)
    await expect(page.getByText(OLD_TOAST)).toHaveCount(0)
    expect(await undoDepth(page)).toBe(depth0 + 1)
    expect(await hashOf(page)).toBe(afterPocket) // the pocket is still there
    expect(await lastError(page)).toBe(lastError0)
    await expect(page.getByText(REASON).first()).toBeVisible()

    // Correcting the entry to another pocket depth redoes the push.
    await page.keyboard.press('Backspace')
    await page.keyboard.type('0.3')
    await expect(page.getByText(REASON)).toHaveCount(0)
    await page.keyboard.press('Enter')
    await page.waitForTimeout(300)
    expect(await undoDepth(page)).toBe(depth0 + 1)
    expect(await hashOf(page)).not.toBe(afterPocket)
  })
})
