import { test, expect, type Page } from '@playwright/test'

declare global {
  interface Window {
    __hew_test?: import('../src/test/harness').HewTestHarness
  }
}

/**
 * Two circles that touch at one point on a box's top, the first tunneled
 * through. Pushing the SECOND disc the whole way through would make the two
 * tunnel walls meet along one line, which Hew's solids cannot hold: the drag
 * says so in the status line and the ghost turns the blocked red as soon as
 * the depth reaches the far side, and the click commits nothing (no toast,
 * no history entry). A blind pocket of the same disc still commits.
 *
 * Driven with REAL mouse events. The scene (box, circles, first tunnel) is
 * built through the harness; only the second disc's push/pull is the
 * gesture under test. The red itself is covered by the PushPullTool unit
 * specs (the ghost's blue/orange/red tints share one 3D overlay with the
 * pocket's cut-red, so a pixel probe cannot tell them apart); here the
 * words carry the state, as for a person who cannot tell the colors apart.
 */

const CAMERA = {
  position: [1, -3.6, 3.4] as [number, number, number],
  target: [1, 1, 0.6] as [number, number, number],
  up: [0, 0, 1] as [number, number, number],
  fovDeg: 45,
}

const REASON =
  "Pushing all the way through here would leave walls that touch along a single line, which a solid can’t have. Push less than the full thickness."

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

const DISC: V3 = [1.2, 1, 1] // the second disc's center, on the top
const FAR_SIDE: V3 = [1.2, 1, -0.2] // past the bottom: a through depth
const POCKET: V3 = [1.2, 1, 0.5] // half the thickness

async function undoDepth(page: Page): Promise<number> {
  return page.evaluate(() => window.__hew_test!.getUndoDepth())
}

test.describe('touching holes: a through push is blocked before the click', () => {
  test('dragging the second touching disc to the far side shows the reason, and the release commits nothing', async ({ page }) => {
    const { lastError0 } = await setup(page)
    await page.getByRole('radio', { name: 'Push/Pull' }).click()
    const depth0 = await undoDepth(page)
    const ids0 = await page.evaluate(() => window.__hew_test!.getObjectIds())
    const hash0 = await page.evaluate(() => window.__hew_test!.getModelStateHash())

    await press(page, DISC)
    await dragTo(page, FAR_SIDE)
    // Blocked while the drag is at the far side, in words.
    await expect(page.getByText(REASON).first()).toBeVisible()

    await page.mouse.up()
    await page.waitForTimeout(250)
    // Nothing happened: no history entry, same objects, same model, and no
    // refusal toast after the click (the old NonManifoldResult words).
    expect(await undoDepth(page)).toBe(depth0)
    expect(await page.evaluate(() => window.__hew_test!.getObjectIds())).toEqual(ids0)
    expect(await page.evaluate(() => window.__hew_test!.getModelStateHash())).toBe(hash0)
    await expect(page.getByText(/run into the object's other geometry/)).toHaveCount(0)
    expect(await page.evaluate(() => window.__hew_test!.getLastError())).toBe(lastError0)
    await page.keyboard.press('Escape')
  })

  test('click-click: a click at the far side commits nothing; backing off to a pocket depth unblocks it and commits', async ({ page }) => {
    const { lastError0 } = await setup(page)
    await page.getByRole('radio', { name: 'Push/Pull' }).click()
    const depth0 = await undoDepth(page)

    // Click on the disc, move to the far side: blocked.
    await press(page, DISC)
    await page.mouse.up()
    await dragTo(page, FAR_SIDE)
    await expect(page.getByText(REASON).first()).toBeVisible()
    await page.mouse.down()
    await page.mouse.up()
    await page.waitForTimeout(250)
    expect(await undoDepth(page)).toBe(depth0)
    await expect(page.getByText(/run into the object's other geometry/)).toHaveCount(0)

    // Back to half the thickness: the reason goes, and the click commits a pocket.
    await dragTo(page, POCKET)
    await expect(page.getByText(REASON)).toHaveCount(0)
    await page.mouse.down()
    await page.mouse.up()
    await page.waitForTimeout(250)
    expect(await page.evaluate(() => window.__hew_test!.getLastError())).toBe(lastError0)
    expect(await undoDepth(page)).toBe(depth0 + 1)
  })

  test('a typed through depth is blocked before Enter; a typed pocket depth commits', async ({ page }) => {
    const { lastError0 } = await setup(page)
    await page.getByRole('radio', { name: 'Push/Pull' }).click()
    const depth0 = await undoDepth(page)

    await press(page, DISC)
    await page.mouse.up()
    await page.keyboard.type('-1')
    await expect(page.getByText(REASON).first()).toBeVisible()
    await page.keyboard.press('Enter')
    await page.waitForTimeout(250)
    expect(await undoDepth(page)).toBe(depth0)
    await expect(page.getByText(/run into the object's other geometry/)).toHaveCount(0)
    await page.keyboard.press('Escape')

    await press(page, DISC)
    await page.mouse.up()
    await page.keyboard.type('-0.5')
    await expect(page.getByText(REASON)).toHaveCount(0)
    await page.keyboard.press('Enter')
    await page.waitForTimeout(250)
    expect(await page.evaluate(() => window.__hew_test!.getLastError())).toBe(lastError0)
    expect(await undoDepth(page)).toBe(depth0 + 1)
  })

  test('hovering the disc without a drag shows no blocked state: the same face takes a pocket', async ({ page }) => {
    const { lastError0 } = await setup(page)
    await page.getByRole('radio', { name: 'Push/Pull' }).click()
    const p = await pagePoint(page, DISC)
    await page.mouse.move(p.x - 4, p.y + 3)
    await page.mouse.move(p.x, p.y, { steps: 6 })
    await page.waitForTimeout(200)
    await expect(page.getByText(REASON)).toHaveCount(0)
  })
})
