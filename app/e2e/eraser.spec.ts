import { test, expect, type Page } from '@playwright/test'
import { clickWorld, moveToWorld, pagePoint, setup, shot, volume, type Vec3 } from './helpers/offset'
import { WALL_SKIP, isProductionShape } from './helpers/preview'

/**
 * Eraser, driven with real pointer events, in both builds: a click erases
 * what a Select click takes (a drawn line, a guide, a dimension, or a solid,
 * through a face too), a drag sweeps several as one undo step, takes a
 * solid only across a sharp edge or its outline, and spares the solid
 * under the lines it crosses, and Escape during a drag drops what it
 * touched while the drag carries on. The crease half
 * (Ctrl-click, which only means something with Smooth) is in
 * eraser-crease.spec.ts; here the production-shape build checks that the
 * modifier does nothing at all (the preview build skips that one test with
 * the wall's reason).
 */

const CAMERA = { position: [3, -3.4, 2.4] as [number, number, number], target: [0.5, 0.5, 0.4] as [number, number, number] }

test('Eraser: a click erases a drawn line; a drag across three erases all of them in one undo step', async ({ page }) => {
  await setup(page, { position: [3.5, -3, 6], target: [3.5, 3.5, 0] })
  const lines: string[] = []
  for (const y of [3, 4, 5]) {
    const c = await page.evaluate((y) => window.__hew_test!.drawLineChain([[3, y, 0], [4, y, 0]]), y)
    lines.push(c.sketch)
  }
  const edgeCount = async (): Promise<number> => {
    let n = 0
    for (const s of lines) {
      try {
        n += (await page.evaluate((s) => window.__hew_test!.getSketchEdgeIds(s), s)).length
      } catch {
        // an emptied sketch is gone
      }
    }
    return n
  }
  expect(await edgeCount()).toBe(3)

  await page.keyboard.press('e')
  await page.waitForTimeout(100)
  await clickWorld(page, [3.5, 3, 0])
  await page.waitForTimeout(200)
  expect(await edgeCount()).toBe(2)
  await page.evaluate(() => window.__hew_test!.undo())
  await page.waitForTimeout(150)
  expect(await edgeCount()).toBe(3)

  // Drag from below the first line to above the last, across x = 3.5.
  const from = await pagePoint(page, [3.5, 2.5, 0])
  const to = await pagePoint(page, [3.5, 5.5, 0])
  await page.mouse.move(from.x, from.y)
  await page.waitForTimeout(60)
  await page.mouse.down()
  const steps = 24
  for (let i = 1; i <= steps; i++) {
    await page.mouse.move(from.x + ((to.x - from.x) * i) / steps, from.y + ((to.y - from.y) * i) / steps)
  }
  await shot(page, 'eraser-sweep')
  await page.mouse.up()
  await page.waitForTimeout(250)
  expect(await edgeCount()).toBe(0)
  await page.evaluate(() => window.__hew_test!.undo())
  await page.waitForTimeout(150)
  expect(await edgeCount()).toBe(3)
})

/** Drag with the button down from `a` to `b` in `steps` moves (no release). */
async function dragWorld(page: Page, a: Vec3, b: Vec3, steps = 16): Promise<void> {
  const from = await pagePoint(page, a)
  const to = await pagePoint(page, b)
  await page.mouse.move(from.x, from.y)
  await page.waitForTimeout(60)
  await page.mouse.down()
  for (let i = 1; i <= steps; i++) {
    await page.mouse.move(from.x + ((to.x - from.x) * i) / steps, from.y + ((to.y - from.y) * i) / steps)
  }
}

/** Continue a drag already under way from where it is to `b`. */
async function dragOnTo(page: Page, a: Vec3, b: Vec3, steps = 16): Promise<void> {
  const from = await pagePoint(page, a)
  const to = await pagePoint(page, b)
  for (let i = 1; i <= steps; i++) {
    await page.mouse.move(from.x + ((to.x - from.x) * i) / steps, from.y + ((to.y - from.y) * i) / steps)
  }
}

/** Every drawn segment in the model. */
async function segmentCount(page: Page): Promise<number> {
  return page.evaluate(() => {
    const h = window.__hew_test!
    return h.getSketchIds().reduce((n, id) => n + h.getSketchSegmentsExact(id).length, 0)
  })
}

test('Eraser: Escape during a drag drops what it touched; the drag carries on and erases what it crosses after', async ({ page }) => {
  await setup(page, { position: [3.5, -3, 6], target: [3.5, 3.5, 0] })
  const a = await page.evaluate(() => window.__hew_test!.drawLineChain([[3, 3, 0], [4, 3, 0]]))
  const b = await page.evaluate(() => window.__hew_test!.drawLineChain([[3, 4, 0], [4, 4, 0]]))
  await page.keyboard.press('e')
  await page.waitForTimeout(100)
  await dragWorld(page, [3.5, 2.5, 0], [3.5, 3.5, 0])
  await expect.poll(() => page.evaluate(() => window.__hew_test!.getSelection().length)).toBe(1)
  await page.keyboard.press('Escape')
  await expect.poll(() => page.evaluate(() => window.__hew_test!.getSelection().length)).toBe(0)
  await dragOnTo(page, [3.5, 3.5, 0], [3.5, 4.5, 0])
  await page.mouse.up()
  await page.waitForTimeout(200)
  const edges = (s: string) => page.evaluate((s) => window.__hew_test!.getSketchEdgeIds(s).length, s).catch(() => 0)
  expect(await edges(a.sketch)).toBe(1)
  expect(await edges(b.sketch)).toBe(0)
})

test('Eraser: a click takes a guide, a dimension, and a solid through a face or an edge; a drag takes them all in one undo step', async ({ page }) => {
  await setup(page, { position: [8, 6, 8], target: [1, 1, 0] })
  const ids = await page.evaluate(() => {
    const h = window.__hew_test!
    const box = h.drawBox([0, 0, 0], [1, 1, 0], 1)
    h.addGuidePoint(4, 0, 0)
    h.addLinearDimension([0, 3, 0], [2, 3, 0], [0, 1, 0], [0, 0, 0, 0, 0, 1])
    return { box }
  })
  const counts = () => page.evaluate(() => {
    const h = window.__hew_test!
    return { objects: h.getObjectCount(), guides: h.getGuideIds().length, annotations: h.getAnnotationIds().length }
  })
  expect(await counts()).toEqual({ objects: 1, guides: 1, annotations: 1 })
  await page.keyboard.press('e')
  await page.waitForTimeout(100)

  // The top face takes the box, as Select and Delete do.
  await clickWorld(page, [0.5, 0.5, 1])
  await expect.poll(counts).toEqual({ objects: 0, guides: 1, annotations: 1 })
  await page.evaluate(() => window.__hew_test!.undo())
  await expect.poll(counts).toEqual({ objects: 1, guides: 1, annotations: 1 })

  await clickWorld(page, [4, 0, 0])
  await expect.poll(counts).toEqual({ objects: 1, guides: 0, annotations: 1 })
  await clickWorld(page, [0.5, 4, 0])
  await expect.poll(counts).toEqual({ objects: 1, guides: 0, annotations: 0 })
  // The top face's front edge.
  await clickWorld(page, [0.5, 1, 1])
  await expect.poll(counts).toEqual({ objects: 0, guides: 0, annotations: 0 })
  for (let i = 0; i < 3; i++) await page.evaluate(() => window.__hew_test!.undo())
  await expect.poll(counts).toEqual({ objects: 1, guides: 1, annotations: 1 })
  expect(await volume(page, ids.box)).toBeCloseTo(1, 6)

  // One stroke over the dimension, the guide, and the box's front edge.
  await dragWorld(page, [0.5, 4, 0], [4, 0, 0], 24)
  await dragOnTo(page, [4, 0, 0], [0.5, 1, 1], 24)
  await shot(page, 'eraser-mixed-sweep')
  await page.mouse.up()
  await expect.poll(counts).toEqual({ objects: 0, guides: 0, annotations: 0 })
  await page.evaluate(() => window.__hew_test!.undo())
  await expect.poll(counts).toEqual({ objects: 1, guides: 1, annotations: 1 })
})

test('Eraser: a drag across the lines drawn on a face erases them and leaves the solid', async ({ page }) => {
  await setup(page, CAMERA)
  const box = await page.evaluate(() => window.__hew_test!.drawBox([0, 0, 0], [1, 1, 0], 1))
  // Two lines across the top face, drawn with the Line tool.
  await page.getByRole('radio', { name: 'Line' }).click()
  for (const x of [0.35, 0.65]) {
    await clickWorld(page, [x, 0.2, 1])
    await clickWorld(page, [x, 0.8, 1])
    await page.keyboard.press('Escape')
  }
  await page.waitForTimeout(150)
  expect(await segmentCount(page)).toBe(2)

  await page.keyboard.press('e')
  await page.waitForTimeout(100)
  // Across both lines, over the face between and around them.
  await dragWorld(page, [0.15, 0.5, 1], [0.85, 0.5, 1], 24)
  await page.mouse.up()
  await page.waitForTimeout(250)
  expect(await segmentCount(page)).toBe(0)
  expect(await page.evaluate(() => window.__hew_test!.getObjectCount())).toBe(1)
  expect(await volume(page, box)).toBeCloseTo(1, 6)
})

test('Eraser: a click anywhere along a curved rim takes the solid, and so does a stroke across it, though the snap there is mostly a corner or a quadrant', async ({ page }) => {
  await setup(page, { position: [3, -3.4, 2.4], target: [0, 0, 0.5] })
  const cylinder = await page.evaluate(() => {
    const h = window.__hew_test!
    const c = h.drawCircle([0, 0, 0], 0.5, 24)
    return h.extrudeRegion(c.sketch, c.region, 1)
  })
  await page.keyboard.press('e')
  await page.waitForTimeout(100)
  const highlighted = () => page.evaluate(() => window.__hew_test!.getHoverHighlight()?.objects ?? [])
  // The top rim all the way round, the far half included (there it is the
  // solid's outline: the cursor is just off the solid), on the rim and a
  // few pixels to either side of it.
  const misses: string[] = []
  for (let i = 0; i < 24; i++) {
    const a = (i / 24) * Math.PI * 2 + (Math.PI / 48) * (i % 3)
    const at = await pagePoint(page, [0.5 * Math.cos(a), 0.5 * Math.sin(a), 1])
    for (const dy of [0, -3, 3]) {
      await page.mouse.move(at.x, at.y + dy)
      await page.waitForTimeout(30)
      if (!(await highlighted()).includes(cylinder)) misses.push(`${((a * 180) / Math.PI).toFixed(1)}° ${dy}px`)
    }
  }
  expect(misses).toEqual([])

  // The middle of the top face takes it too.
  await moveToWorld(page, [0, 0, 1])
  await expect.poll(highlighted).toEqual([cylinder])

  // A stroke from the top face across the near rim onto the side never
  // leaves the solid: it takes it through the rim, wherever it crosses.
  const count = () => page.evaluate(() => window.__hew_test!.getObjectCount())
  const kept: number[] = []
  for (const deg of [-110, -80, -50, -20, 10]) {
    const a = (deg * Math.PI) / 180
    await dragWorld(page, [0.2 * Math.cos(a), 0.2 * Math.sin(a), 1], [0.5 * Math.cos(a), 0.5 * Math.sin(a), 0.6], 16)
    await page.mouse.up()
    await page.waitForTimeout(150)
    if ((await count()) !== 0) kept.push(deg)
    else await page.evaluate(() => window.__hew_test!.undo())
    await expect.poll(count).toBe(1)
  }
  expect(kept).toEqual([])
})

test('Eraser: a stroke across the outline of a solid with no sharp edge takes it; one that stays on it does not', async ({ page }) => {
  await setup(page, CAMERA)
  const box = await page.evaluate(() => window.__hew_test!.drawBox([0, 0, 0], [1, 1, 0], 1))
  // Every edge softened: no edge is left to cross, only the outline.
  expect(await page.evaluate((id) => window.__hew_test!.softenByAngle(id, 100), box)).toBeGreaterThan(0)
  const count = () => page.evaluate(() => window.__hew_test!.getObjectCount())
  await page.keyboard.press('e')
  await page.waitForTimeout(100)
  // From the top face over the softened front edge onto the front face:
  // the stroke never leaves the box.
  await dragWorld(page, [0.5, 0.5, 1], [0.5, 0, 0.5], 16)
  await page.mouse.up()
  await page.waitForTimeout(250)
  expect(await count()).toBe(1)
  // From the ground in front, over the outline onto the front face.
  await dragWorld(page, [0.5, -0.8, 0], [0.5, 0, 0.5], 16)
  await page.mouse.up()
  await expect.poll(count).toBe(0)
})

test('Eraser: Ctrl-click on a solid edge erases the solid as a plain click does, and no hint mentions creasing', async ({ page }) => {
  // The gated-off half: only the production-shape build has the crease modifier off.
  // The preview build creases on Ctrl-click; eraser-crease.spec.ts drives that.
  test.skip(!isProductionShape, `${WALL_SKIP}the crease modifier is off only in the production-shape build (HEW_PREVIEW=0); creasing is driven in eraser-crease.spec.ts`)
  await setup(page, CAMERA)
  await page.evaluate(() => window.__hew_test!.drawBox([0, 0, 0], [1, 1, 0], 1))
  await page.keyboard.press('e')
  await page.waitForTimeout(100)
  // The modifier is ignored: the tool reads as if Ctrl were not held.
  await page.keyboard.down('Control')
  await moveToWorld(page, [1, 0, 0.5])
  await page.waitForTimeout(150)
  await expect(page.getByText(/^Click to erase this item\.$/).first()).toBeVisible()
  await page.mouse.down()
  await page.mouse.up()
  await page.keyboard.up('Control')
  await page.waitForTimeout(250)
  expect(await page.evaluate(() => window.__hew_test!.getObjectCount())).toBe(0)
  await expect(page.getByText(/crease|smooth/i)).toHaveCount(0)
})
