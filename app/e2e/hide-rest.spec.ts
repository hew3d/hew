import { test, expect, type Page, type TestInfo } from '@playwright/test'
import { inferenceChip } from './helpers/inferenceChip'
import { outlinerEditingChips } from './helpers/outliner'
import { expectNoRefusalToast, watchToasts } from './helpers/partLabels'

/**
 * View ▸ Hide Rest of Model (docs/design/v16/working-in-a-model.md, acceptance
 * playtest lines 1 to 9), through the real UI, real pointer input and the real
 * wasm kernel. "Gone" is read from the rendered pixels and from what the
 * pointer still snaps to.
 */

declare global {
  interface Window {
    __hew_test?: import('../src/test/harness').HewTestHarness
  }
}

type Vec3 = [number, number, number]
type Rgb = { r: number; g: number; b: number } | null

const dist = (a: Rgb, b: Rgb): number =>
  a === null || b === null ? 999 : Math.abs(a.r - b.r) + Math.abs(a.g - b.g) + Math.abs(a.b - b.b)

test.beforeEach(async ({ page }) => {
  await page.addInitScript(() => {
    localStorage.setItem('hew.settings.trayLayout', JSON.stringify({ modelInfo: true, objectInfo: true, materials: false, tags: true, scenes: true }))
    localStorage.setItem('hew.settings.sceneTransitions', 'false')
    localStorage.setItem('hew:shellMode', 'editor')
  })
  await page.goto('/')
  await page.waitForFunction(() => window.__hew_test?.isReady() === true, null, { timeout: 15_000 })
  await watchToasts(page)
})

test.afterEach(async ({ page }, info: TestInfo) => {
  await expectNoRefusalToast(page, info)
})

/** A camera that looks at `center` from the front and above, `d` meters away. */
async function lookAt(page: Page, center: Vec3, d: number): Promise<void> {
  await page.evaluate(
    ([c, away]) => {
      const cc = c as Vec3
      window.__hew_test!.setCamera({
        position: [cc[0], cc[1] - (away as number), cc[2] + (away as number) * 0.7],
        target: cc,
      })
    },
    [center, d] as [Vec3, number],
  )
  await page.waitForTimeout(100)
}

const pixel = (page: Page, p: Vec3) => page.evaluate((w) => window.__hew_test!.pixelColorAt(w), p)

async function onPage(page: Page, p: Vec3): Promise<{ x: number; y: number }> {
  const box = await page.locator('canvas').first().boundingBox()
  if (box === null) throw new Error('no canvas')
  const s = await page.evaluate((w) => window.__hew_test!.worldToScreen(w), p)
  return { x: box.x + s.x, y: box.y + s.y }
}

/** Move first (settles the hover pick before the down), then click. */
async function hover(page: Page, p: Vec3): Promise<void> {
  const s = await onPage(page, p)
  await page.mouse.move(s.x - 4, s.y - 4)
  await page.waitForTimeout(40)
  await page.mouse.move(s.x, s.y)
  await page.waitForTimeout(150)
}

async function clickWorld(page: Page, p: Vec3): Promise<void> {
  await hover(page, p)
  await page.mouse.down()
  await page.mouse.up()
  await page.waitForTimeout(150)
}

async function dblClickWorld(page: Page, p: Vec3): Promise<void> {
  const s = await onPage(page, p)
  await page.mouse.move(s.x, s.y)
  await page.mouse.click(s.x, s.y, { clickCount: 2 })
  await page.waitForTimeout(200)
}

const tool = (page: Page, name: 'Select' | 'Line' | 'Push/Pull') => page.getByRole('radio', { name }).click()

async function toggleHideRest(page: Page): Promise<void> {
  const bar = page.getByTestId('menu-bar')
  await bar.getByRole('button', { name: 'View' }).click()
  await bar.getByText(/^✓?Hide Rest of Model$/).click()
  await page.waitForTimeout(100)
}

async function expectHideRestChecked(page: Page, checked: boolean): Promise<void> {
  const bar = page.getByTestId('menu-bar')
  await bar.getByRole('button', { name: 'View' }).click()
  await expect(bar.getByText(/^✓?Hide Rest of Model$/)).toHaveText(checked ? /^✓/ : /^Hide/)
  await bar.getByRole('button', { name: 'View' }).click()
}

const selection = (page: Page) => page.evaluate(() => window.__hew_test!.getSelection().map((n) => `${n.kind}:${n.id}`))
const editing = (page: Page) => outlinerEditingChips(page)

/** A box (`a`) in a group and a loose box (`b`) beside it, framed. */
async function groupedAndLoose(page: Page) {
  const ids = await page.evaluate(() => {
    const h = window.__hew_test!
    const a = h.drawBox([0, 0, 0], [1, 1, 0], 1)
    const b = h.drawBox([3, 0, 0], [4, 1, 0], 1)
    const group = h.groupNodes([{ kind: 'object', id: a }])
    return { a, b, group }
  })
  await lookAt(page, [2, 0.5, 0.5], 9)
  return {
    ...ids,
    inside: [0.5, 0.5, 1] as Vec3,
    outside: [3.5, 0.5, 1] as Vec3,
    outsideCorner: [4, 0, 1] as Vec3,
    empty: [2, 5, 0] as Vec3,
  }
}

test('lines 1 to 3: the box outside an open group dims, then disappears, cannot be snapped to, and a double-click there closes the group', async ({ page }) => {
  const m = await groupedAndLoose(page)
  const full = await pixel(page, m.outside)
  const empty = await pixel(page, m.empty)
  expect(dist(full, empty)).toBeGreaterThan(20)

  // 1. Hide Rest off: the other box dims.
  await tool(page, 'Select')
  await dblClickWorld(page, m.inside)
  await expect(editing(page)).toHaveCount(1)
  const dimmed = await pixel(page, m.outside)
  expect(dist(dimmed, empty)).toBeGreaterThan(5)
  expect(dist(dimmed, full)).toBeGreaterThan(10)

  // Control for line 2: the dimmed box's corner still snaps.
  await tool(page, 'Line')
  await hover(page, m.outsideCorner)
  await expect.poll(() => inferenceChip(page)).toMatch(/Endpoint/)

  await toggleHideRest(page)
  await expectHideRestChecked(page, true)
  expect(dist(await pixel(page, m.outside), empty)).toBeLessThan(12)

  // 2. No snap marker where the box was; a line drawn inside stays.
  await tool(page, 'Line')
  await hover(page, m.outsideCorner)
  await expect.poll(() => inferenceChip(page)).not.toMatch(/Endpoint|Midpoint|Edge|Face/)
  const sketches = await page.evaluate(() => window.__hew_test!.getSketchIds().length)
  await clickWorld(page, [1.5, -0.5, 0])
  await clickWorld(page, [2.2, -0.5, 0])
  await page.keyboard.press('Escape') // ends the line chain
  await expect.poll(() => page.evaluate(() => window.__hew_test!.getSketchIds().length)).toBeGreaterThan(sketches)
  await expect(editing(page)).toHaveCount(1)
  await hover(page, [2.2, -0.5, 0])
  await expect.poll(() => inferenceChip(page)).toMatch(/Endpoint/)

  // 3. Double-click where the other box was: the group closes and it is back.
  await tool(page, 'Select')
  await dblClickWorld(page, m.outside)
  await expect(editing(page)).toHaveCount(0)
  await lookAt(page, [2, 0.5, 0.5], 9)
  expect(dist(await pixel(page, m.outside), full)).toBeLessThan(12)
})

test('line 4: a loose drawn line outside the group stays, dimmed, and still snaps', async ({ page }) => {
  await page.evaluate(() => window.__hew_test!.drawLineChain([[2, -1, 0], [3, -1, 0]]))
  const m = await groupedAndLoose(page)
  await toggleHideRest(page)
  await tool(page, 'Select')
  await dblClickWorld(page, m.inside)
  await expect(editing(page)).toHaveCount(1)
  await tool(page, 'Line')
  await hover(page, [3, -1, 0])
  await expect.poll(() => inferenceChip(page)).toMatch(/Endpoint/)
})

test('line 5: the other copies of the edited component disappear, no drag preview shows on them, and all show the edit after leaving', async ({ page }) => {
  const ids = await page.evaluate(() => {
    const h = window.__hew_test!
    const a = h.drawBox([0, 0, 0], [1, 1, 0], 1)
    const made = h.makeComponent([a])
    const second = h.placeInstance(made.component, 3, 0, 0)
    const third = h.placeInstance(made.component, 6, 0, 0)
    h.groupNodes([{ kind: 'instance', id: third }])
    return { first: made.instance, second, third }
  })
  await lookAt(page, [3.5, 0.5, 1], 13)
  const tops: Vec3[] = [[3.5, 0.5, 1], [6.5, 0.5, 1]]
  const empty = await pixel(page, [1.75, 6, 0])
  for (const t of tops) expect(dist(await pixel(page, t), empty)).toBeGreaterThan(20)

  await tool(page, 'Select')
  await dblClickWorld(page, [0.5, 0.5, 1])
  await expect(editing(page)).toHaveCount(1)
  await toggleHideRest(page)
  for (const t of tops) expect(dist(await pixel(page, t), empty)).toBeLessThan(12)

  // Arm Push/Pull on the top face and drag one meter up without committing.
  await tool(page, 'Push/Pull')
  await clickWorld(page, [0.5, 0.5, 1])
  await hover(page, [0.5, 0.5, 2])
  // Where the front wall of each sibling's preview prism would be.
  for (const x of [3.5, 6.5]) {
    expect(dist(await pixel(page, [x, 0, 1.5]), await pixel(page, [x - 1.5, 0, 1.5]))).toBeLessThan(12)
  }
  await page.mouse.down()
  await page.mouse.up()
  await page.waitForTimeout(200)

  // Leave: all three show the edit.
  await tool(page, 'Select')
  await page.keyboard.press('Escape')
  await expect(editing(page)).toHaveCount(0)
  await lookAt(page, [3.5, 0.5, 1], 13)
  for (const x of [0, 3, 6]) {
    await expect
      .poll(() => page.evaluate((px) => window.__hew_test!.pickFace([px + 0.5, 0.5, 10], [0, 0, -1]) !== null, x))
      .toBe(true)
    // The front wall now reaches above the old top.
    expect(dist(await pixel(page, [x + 0.5, 0, 1.5]), empty)).toBeGreaterThan(20)
  }
  expect(ids.second).not.toBe(ids.third)
})

test('line 6: Zoom Extents inside a component frames what is visible', async ({ page }) => {
  await page.evaluate(() => {
    const h = window.__hew_test!
    const a = h.drawBox([0, 0, 0], [1, 1, 0], 1)
    const made = h.makeComponent([a])
    h.placeInstance(made.component, 40, 0, 0)
    h.drawBox([60, 0, 0], [61, 1, 0], 1)
  })
  await lookAt(page, [0.5, 0.5, 0.5], 6)
  await tool(page, 'Select')
  await dblClickWorld(page, [0.5, 0.5, 1])
  await expect(editing(page)).toHaveCount(1)
  await toggleHideRest(page)
  await page.evaluate(() => window.__hew_test!.zoomExtents())
  await expect
    .poll(() => page.evaluate(() => window.__hew_test!.getCamera().target[0]))
    .toBeCloseTo(0.5, 0)
})

test('line 7: a print made inside a component shows the whole model, and a Scene saved there hides nothing', async ({ page }) => {
  // Three 40 mm cubes spanning 150 mm along X, so a 1:1 Top print measures them.
  await page.evaluate(() => {
    const h = window.__hew_test!
    h.print.arm()
    const a = h.drawBox([0, 0, 0], [0.04, 0.04, 0], 0.04)
    h.makeComponent([a])
    h.drawBox([0.055, 0, 0], [0.095, 0.04, 0], 0.04)
    h.drawBox([0.11, 0, 0], [0.15, 0.04, 0], 0.04)
  })
  await lookAt(page, [0.075, 0.02, 0.02], 0.4)
  await tool(page, 'Select')
  await dblClickWorld(page, [0.02, 0.02, 0.04])
  await expect(editing(page)).toHaveCount(1)
  await toggleHideRest(page)
  const empty = await pixel(page, [0.075, 0.2, 0])
  expect(dist(await pixel(page, [0.13, 0.02, 0.04]), empty)).toBeLessThan(12)

  const bar = page.getByTestId('menu-bar')
  await bar.getByRole('button', { name: 'File' }).click()
  await page.getByText('Print…', { exact: true }).click()
  const dialog = page.getByRole('dialog', { name: 'Print Layout' })
  await dialog.getByRole('button', { name: 'Scaled' }).click()
  await dialog.locator('#print-view-select').selectOption('top')
  await dialog.locator('#print-paper-select').selectOption('letter')
  await dialog.getByTestId('print-style').getByRole('button', { name: 'As shown' }).click()
  const scale = dialog.locator('#print-scale-select')
  const options = await scale.locator('option').allTextContents()
  await scale.selectOption({ index: options.findIndex((t) => t.startsWith('1:1 ') || t === '1:1') })
  await dialog.getByTestId('print-confirm').click()
  await expect(dialog).toHaveAttribute('data-status', 'sent', { timeout: 30_000 })
  // The threshold also counts lines printed faded.
  const inked = await page.evaluate(() => window.__hew_test!.print.pageDarkBounds(0, 235))
  expect(inked).not.toBeNull()
  expect(Math.abs(inked!.w - (150 / 25.4) * 300)).toBeLessThanOrEqual(10)
  await page.keyboard.press('Escape')
  await expect(dialog).toBeHidden()
  // The screen is as it was before the print.
  await lookAt(page, [0.075, 0.02, 0.02], 0.4)
  expect(dist(await pixel(page, [0.13, 0.02, 0.04]), empty)).toBeLessThan(12)

  // Save a Scene, leave, apply it: nothing is hidden.
  await page.getByRole('button', { name: 'Add Scene' }).first().click()
  await page.keyboard.press('Escape') // keeps the auto name
  await expect(page.getByTestId('scene-row')).toHaveCount(1)
  await page.locator('canvas').first().focus()
  await page.keyboard.press('Escape')
  await expect(editing(page)).toHaveCount(0)
  await page.getByTestId('scene-row').first().click()
  await page.waitForTimeout(200)
  for (const x of [0.02, 0.075, 0.13]) {
    expect(dist(await pixel(page, [x, 0.02, 0.04]), empty)).toBeGreaterThan(20)
  }
})

test('line 8: an outside box selected in the Outliner shows dimmed until it is deselected', async ({ page }) => {
  const m = await groupedAndLoose(page)
  const full = await pixel(page, m.outside)
  const empty = await pixel(page, m.empty)
  await toggleHideRest(page)
  await tool(page, 'Select')
  await dblClickWorld(page, m.inside)
  await expect(editing(page)).toHaveCount(1)
  expect(dist(await pixel(page, m.outside), empty)).toBeLessThan(12)

  await page.locator(`[data-drop-target="object:${m.b}"]`).click()
  await expect.poll(() => selection(page)).toEqual([`object:${m.b}`])
  await expect.poll(async () => dist(await pixel(page, m.outside), empty)).toBeGreaterThan(5)
  expect(dist(await pixel(page, m.outside), full)).toBeGreaterThan(10)
  await expect(editing(page)).toHaveCount(1)

  await clickWorld(page, m.empty)
  await expect.poll(() => selection(page)).toEqual([])
  await expect.poll(async () => dist(await pixel(page, m.outside), empty)).toBeLessThan(12)
  await expect(editing(page)).toHaveCount(1)
})

test('line 9: Escape ends an isolation inside the group and the rest stays hidden', async ({ page }) => {
  const ids = await page.evaluate(() => {
    const h = window.__hew_test!
    const a = h.drawBox([0, 0, 0], [1, 1, 0], 1)
    const c = h.drawBox([1.5, 0, 0], [2.5, 1, 0], 1)
    h.drawBox([4, 0, 0], [5, 1, 0], 1)
    h.groupNodes([{ kind: 'object', id: a }, { kind: 'object', id: c }])
    return { a, c }
  })
  await lookAt(page, [2.5, 0.5, 0.5], 10)
  const first: Vec3 = [0.5, 0.5, 1]
  const second: Vec3 = [2, 0.5, 1]
  const outside: Vec3 = [4.5, 0.5, 1]
  const empty = await pixel(page, [2.5, 5, 0])
  await toggleHideRest(page)
  await tool(page, 'Select')
  await dblClickWorld(page, first)
  await expect(editing(page)).toHaveCount(1)

  expect(await page.evaluate((id) => window.__hew_test!.isolate([{ kind: 'object', id }]), ids.a)).toBe(1)
  await expect(page.locator('[data-isolation-bar]')).toContainText('Showing 1 object')
  await lookAt(page, [2.5, 0.5, 0.5], 10)
  expect(dist(await pixel(page, second), empty)).toBeLessThan(12)

  await page.keyboard.press('Escape')
  await expect(page.locator('[data-isolation-bar]')).toHaveCount(0)
  await expect(editing(page)).toHaveCount(1)
  await lookAt(page, [2.5, 0.5, 0.5], 10)
  expect(dist(await pixel(page, second), empty)).toBeGreaterThan(20)
  expect(dist(await pixel(page, outside), empty)).toBeLessThan(12)
})
