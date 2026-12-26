import { test, expect, type Locator, type Page, type TestInfo } from './helpers/test'
import { settleFrame } from './helpers/render'
import { MULTI_CLICK_MS } from '../src/viewport/multiClick'
import { requiresPreview } from './helpers/preview'
import { outlinerEditingChips } from './helpers/outliner'

// Drives a Preview feature: skipped in the production-shape run (e2e/helpers/preview.ts).
requiresPreview('fillet')

declare global {
  interface Window {
    __hew_test?: import('../src/test/harness').HewTestHarness
    __filletPreviewProfiles?: Array<{ id: string; shape: string }>
  }
}

/**
 * The Fillet tool (Shift+F), driven with real pointer and keyboard events:
 * hover highlight, the gizmo that appears on arming, sizing by dragging its
 * handle, a click on the handle to finish, typed retype, the clamp message,
 * Shift-click collection, double-click repeat, the Alt tap chamfer, the
 * Push/Pull resize, editing a band by its handle, deleting a blend from its
 * hover, and undo/redo of the whole run by document state hash. The harness
 * only builds the box, reads back state, and stands in for hovering one
 * bottom edge.
 *
 * Set HEW_E2E_SHOTS to a directory to keep the screenshots there.
 */

const CAMERA = {
  position: [7, -7, 6] as [number, number, number],
  target: [1, 1, 0.5] as [number, number, number],
  up: [0, 0, 1] as [number, number, number],
  fovDeg: 45,
}

async function setup(page: Page): Promise<void> {
  await page.goto('/')
  await page.waitForFunction(() => window.__hew_test?.isReady() === true, null, { timeout: 60_000 })
  await page.evaluate((cam) => {
    window.__hew_test!.setLengthUnit('mm')
    window.__hew_test!.setCamera(cam)
  }, CAMERA)
  await page.waitForTimeout(100)
}

async function pagePoint(page: Page, w: [number, number, number]): Promise<{ x: number; y: number }> {
  const box = await page.locator('canvas').first().boundingBox()
  if (box === null) throw new Error('no canvas')
  const p = await page.evaluate((w) => window.__hew_test!.worldToScreen(w), w)
  if (p.behind) throw new Error(`world point ${w.join(',')} is behind the camera`)
  return { x: box.x + p.x, y: box.y + p.y }
}

async function moveToWorld(page: Page, w: [number, number, number]): Promise<void> {
  const p = await pagePoint(page, w)
  await page.mouse.move(p.x, p.y, { steps: 3 })
}

async function clickWorld(page: Page, w: [number, number, number]): Promise<void> {
  await moveToWorld(page, w)
  await page.mouse.down()
  await page.mouse.up()
}

async function shot(page: Page, info: TestInfo, name: string): Promise<void> {
  await settleFrame(page)
  const dir = process.env.HEW_E2E_SHOTS
  await page.screenshot({ path: dir ? `${dir}/${name}.png` : info.outputPath(`${name}.png`) })
}

const SQRT2 = Math.SQRT2

/** Where the radius handle sits on the top front edge of the 2 m box once
 *  that edge is armed: off the edge at [1, 0, 1] along the bisector of the
 *  top and front faces, `size` meters out. */
function topFrontHandle(size: number): [number, number, number] {
  return [1, -size / SQRT2, 1 + size / SQRT2]
}

/** The same for the top back edge, armed at [1, 2, 1]. */
function topBackHandle(size: number): [number, number, number] {
  return [1, 2 + size / SQRT2, 1 + size / SQRT2]
}

/** Press on the handle at `from`, drag to `to`, let go. */
async function dragHandle(
  page: Page,
  from: [number, number, number],
  to: [number, number, number],
): Promise<void> {
  await moveToWorld(page, from)
  await page.mouse.down()
  await moveToWorld(page, to)
  await page.mouse.up()
  await page.waitForTimeout(100)
}

/** Escape and the Save profile… row hand the keyboard back to the tool: no
 *  control inside the card keeps focus. */
async function expectNoCardFocus(card: Locator): Promise<void> {
  await expect.poll(() => card.evaluate(el => el.contains(document.activeElement))).toBe(false)
}

const hash = (page: Page): Promise<string> => page.evaluate(() => window.__hew_test!.getModelStateHash())
const depth = (page: Page): Promise<number> => page.evaluate(() => window.__hew_test!.getUndoDepth())
const features = (page: Page, id: string) => page.evaluate((id) => window.__hew_test!.blendFeatures(id), id)

test('Fillet: activating with an object selected arms all its sharp edges', async ({ page }) => {
  await setup(page)
  const id = await page.evaluate(() => window.__hew_test!.drawBox([0, 0, 0], [2, 2, 0], 1))
  await page.evaluate((id) => window.__hew_test!.selectObjects([id]), id)
  // The harness selects through app state; let the selection commit before
  // the shortcut, as a person's click-then-key always does.
  await expect(page.getByText('1 object')).toBeVisible()
  await page.keyboard.press('Shift+F')
  // Armed straight away: typing a size and Enter rounds every edge, no clicks.
  await page.keyboard.type('10')
  await page.keyboard.press('Enter')
  await page.waitForTimeout(200)
  expect((await features(page, id)).filter((r) => r.kind === 'fillet').length).toBeGreaterThan(0)
})

test('Fillet: pick, size, retype, clamp, collect, repeat, chamfer, resize, delete, undo and redo', async ({ page }, info) => {
  test.setTimeout(120_000)
  await setup(page)
  const id = await page.evaluate(() => window.__hew_test!.drawBox([0, 0, 0], [2, 2, 0], 1))
  const hashes: string[] = [await hash(page)]
  const depths: number[] = [await depth(page)]

  // 1. Shift+F, then hover the top front edge: it highlights.
  await page.keyboard.press('Shift+F')
  await expect(page.getByText('Click an edge or a face to round it', { exact: false })).toBeVisible()
  await moveToWorld(page, [1, 0.03, 1])
  await page.waitForTimeout(150)
  await shot(page, info, '01-hover-edge')
  const px = await page.evaluate(() => window.__hew_test!.pixelColorAt([1, 0, 1]))
  expect(px, 'the edge pixel under the highlight').not.toBeNull()
  expect(px!.r).toBeGreaterThan(180)
  expect(px!.g).toBeGreaterThan(100)
  expect(px!.b).toBeLessThan(110)

  // 2. Click the edge: it arms at once at a tenth of its 2 m length (0.2),
  // with the handle off the edge and the value beside it. Nothing is
  // committed yet, and moving the pointer sizes nothing.
  await clickWorld(page, [1, 0.03, 1])
  await page.waitForTimeout(150)
  // At this zoom the handle sits within a few pixels of the pointer, so the
  // line may already read as the over-the-handle hint.
  await expect(page.getByText(/Drag (the|this) handle/)).toBeVisible()
  await expect(page.getByTestId('measurement-box').getByText('Radius', { exact: true })).toBeVisible()
  expect(await features(page, id)).toHaveLength(0)
  await shot(page, info, '02-armed-gizmo')
  const armedPx = await page.evaluate((w) => window.__hew_test!.pixelColorAt(w), topFrontHandle(0.2))
  await moveToWorld(page, [1, 0.6, 1])
  await page.waitForTimeout(100)
  expect(await features(page, id)).toHaveLength(0)

  // Drag the handle out along its line to 0.5 and let go: still armed, the
  // preview holds at the new size.
  await dragHandle(page, topFrontHandle(0.2), topFrontHandle(0.5))
  await expect(page.getByText(/Drag (the|this) handle/)).toBeVisible()
  expect(await features(page, id)).toHaveLength(0)
  await shot(page, info, '02b-handle-dragged')

  // A click on the handle, with no drag, finishes: one blend at 0.5.
  await clickWorld(page, topFrontHandle(0.5))
  await page.waitForTimeout(150)
  let rows = await features(page, id)
  expect(rows).toHaveLength(1)
  expect(rows[0].kind).toBe('fillet')
  expect(rows[0].size!).toBeGreaterThan(0.45)
  expect(rows[0].size!).toBeLessThan(0.55)
  // The handle is gone from where it stood.
  const doneHandlePx = await page.evaluate((w) => window.__hew_test!.pixelColorAt(w), topFrontHandle(0.5))
  expect(doneHandlePx).not.toEqual(armedPx)
  hashes.push(await hash(page))
  depths.push(await depth(page))

  // 3. Type 5 (millimeters), Enter: the same fillet at 5 mm, still one blend.
  await page.keyboard.type('5')
  await page.keyboard.press('Enter')
  await page.waitForTimeout(150)
  rows = await features(page, id)
  expect(rows).toHaveLength(1)
  expect(rows[0].size!).toBeCloseTo(0.005, 6)
  hashes[1] = await hash(page) // a retype replaces the step, it does not add one
  depths[1] = await depth(page)
  await shot(page, info, '03-retyped')

  // 4. Arm the top back edge, then drag its handle far past what the box
  // allows: the preview clamps and the status line names the limit.
  await clickWorld(page, [1, 1.97, 1])
  // The 5 mm handle sits within a few pixels of that click, so a press on
  // it inside the double-click window is the click's second half (a double
  // click finishes the pick). Wait the window out: this is a fresh press.
  await page.waitForTimeout(MULTI_CLICK_MS + 100)
  // It arms at the last size made, 5 mm, so that is where its handle is.
  await dragHandle(page, topBackHandle(0.005), topBackHandle(1.6))
  await page.waitForTimeout(150)
  await expect(page.getByText('Radius limited to', { exact: false })).toBeVisible()
  await shot(page, info, '04-clamped')
  await page.keyboard.press('Escape')
  expect(await hash(page)).toBe(hashes[1]) // nothing committed

  // 5. Shift-click two edges, type 2, Enter: both rounded in one undo step.
  await page.keyboard.down('Shift')
  await clickWorld(page, [0.03, 1, 1])
  await clickWorld(page, [1, 1.97, 1])
  await page.keyboard.up('Shift')
  await page.keyboard.type('2')
  await page.keyboard.press('Enter')
  await page.waitForTimeout(150)
  rows = await features(page, id)
  expect(rows.length).toBeGreaterThanOrEqual(2)
  hashes.push(await hash(page))
  depths.push(await depth(page))
  await shot(page, info, '05-collected')

  // 6. Double-click another edge: the last size (2 mm) is repeated on it.
  const before = rows.length
  const p = await pagePoint(page, [2, 1, 0.03])
  await page.mouse.move(p.x, p.y, { steps: 3 })
  await page.mouse.dblclick(p.x, p.y)
  await page.waitForTimeout(200)
  rows = await features(page, id)
  expect(rows.length).toBeGreaterThan(before)
  expect(rows[rows.length - 1].size!).toBeCloseTo(0.002, 6)
  hashes.push(await hash(page))
  depths.push(await depth(page))

  // 7. Alt (a tap) swaps to Chamfer; type 3 on the bottom front edge of a
  // second box (clear of the first box's blends).
  const id2 = await page.evaluate(() => window.__hew_test!.drawBox([3, 0, 0], [5, 2, 0], 1))
  hashes.push(await hash(page))
  depths.push(await depth(page))
  await page.keyboard.press('Alt')
  await clickWorld(page, [4, 0.02, 0.03])
  await page.keyboard.type('3')
  await page.keyboard.press('Enter')
  await page.waitForTimeout(150)
  rows = await features(page, id2)
  expect(rows.some((r) => r.kind === 'chamfer')).toBe(true)
  hashes.push(await hash(page))
  depths.push(await depth(page))
  await shot(page, info, '07-chamfer')
  await page.keyboard.press('Alt') // back to Round

  // 8. Push/Pull on a strip facet changes the radius. The box's top front
  // edge takes a 0.2 fillet (the harness stands in for hovering it).
  await page.keyboard.press('Escape')
  const big = await page.evaluate(
    (id) => window.__hew_test!.filletEdges(id, [[4, 0, 1]], '{"kind":"round","radius":0.2,"segments":6}'),
    id2,
  )
  expect(big).toHaveLength(1)
  hashes.push(await hash(page))
  depths.push(await depth(page))
  const bigSize = (await features(page, id2)).find((r) => r.kind === 'fillet')!.size!
  const strip: [number, number, number] = [4, 0.0586, 0.9414]
  await page.keyboard.press('p')
  await clickWorld(page, strip)
  await page.keyboard.type('30')
  await page.keyboard.press('Enter')
  await page.waitForTimeout(200)
  const resized = (await features(page, id2)).filter((r) => r.kind === 'fillet')
  expect(resized).toHaveLength(1)
  expect(Math.abs(resized[0].size! - bigSize)).toBeGreaterThan(1e-4)
  hashes.push(await hash(page))
  depths.push(await depth(page))
  await shot(page, info, '08-pushpull')

  // 9. Edit the band. A side view, so the handle's line runs across the
  // screen instead of at the eye. Click the band: its handle appears on it at
  // the current size, out along the band's normal.
  const bandSize = (await features(page, id2)).find((r) => r.kind === 'fillet')!.size!
  await page.evaluate(() => window.__hew_test!.setCamera({
    position: [14, 1, 1.5], target: [4, 1, 0.6], up: [0, 0, 1], fovDeg: 14,
  }))
  await settleFrame(page)
  // A point on the blend's strip: the middle of the facet 37.5 degrees round
  // the arc of the top front edge (x = 4), the arc's centre r in from both faces.
  const bandAt = (r: number): [number, number, number] => {
    const a = (37.5 * Math.PI) / 180
    const rr = r * Math.cos((7.5 * Math.PI) / 180)
    return [4, r - rr * Math.cos(a), 1 - r + rr * Math.sin(a)]
  }
  await page.keyboard.press('Shift+F')
  await moveToWorld(page, bandAt(bandSize))
  await page.waitForTimeout(150)
  await expect(page.getByText('Click to resize this fillet', { exact: false })).toBeVisible()
  await page.mouse.down()
  await page.mouse.up()
  await page.waitForTimeout(150)
  await expect(page.getByText('Drag the handle or type a size', { exact: false })).toBeVisible()
  await shot(page, info, '09a-edit-handle')
  // Esc closes the edit with nothing changed.
  await page.keyboard.press('Escape')
  expect((await features(page, id2)).filter((r) => r.kind === 'fillet')[0].size!).toBeCloseTo(bandSize, 9)

  // Press on the band, drag outward along its bisector, let go: one gesture
  // that resizes and keeps the edit open. A click on empty space finishes it.
  // This press lands where the click above did, so wait out the double-click
  // window: inside it the press counts as that click's second half.
  await page.waitForTimeout(MULTI_CLICK_MS + 100)
  await dragHandle(page, bandAt(bandSize), [4, -0.17, 1.17])
  await expect(page.getByText('Drag the handle or type a size', { exact: false })).toBeVisible()
  await shot(page, info, '09b-edit-dragged')
  expect((await features(page, id2)).filter((r) => r.kind === 'fillet')[0].size!).toBeCloseTo(bandSize, 9) // not yet
  await page.mouse.click(930, 480)
  await page.waitForTimeout(250)
  const edited = (await features(page, id2)).filter((r) => r.kind === 'fillet')
  expect(edited).toHaveLength(1)
  // Sized by where the pointer let go; the exact figure depends on the facet
  // under the press, so the check is that the band grew.
  expect(edited[0].size!).toBeGreaterThan(bandSize + 0.03)
  hashes.push(await hash(page))
  depths.push(await depth(page))

  // 10. Hover the blend and press Delete: its sharp edge is restored.
  await page.keyboard.press('Shift+F')
  // The strip's middle, on the arc itself (its 45 degree point).
  const mid = edited[0].size! * (1 - 1 / SQRT2)
  await moveToWorld(page, [4, mid, 1 - mid])
  await page.waitForTimeout(150)
  await expect(page.getByText('Click to resize this fillet', { exact: false })).toBeVisible()
  await page.keyboard.press('Delete')
  await page.waitForTimeout(200)
  expect((await features(page, id2)).filter((r) => r.kind === 'fillet')).toHaveLength(0)
  hashes.push(await hash(page))
  depths.push(await depth(page))
  await shot(page, info, '10-deleted')

  // 11. Undo back through every recorded step to the bare box, then redo
  // them all; each stop's state hash matches the one recorded going forward.
  // (A harness-built box is two steps, so walk by undo depth.)
  for (let i = hashes.length - 1; i > 0; i--) {
    while ((await depth(page)) > depths[i - 1]) await page.evaluate(() => window.__hew_test!.undo())
    expect(await hash(page), `after undoing back to step ${i - 1}`).toBe(hashes[i - 1])
  }
  for (let i = 1; i < hashes.length; i++) {
    while ((await depth(page)) < depths[i]) await page.evaluate(() => window.__hew_test!.redo())
    expect(await hash(page), `after redoing to step ${i}`).toBe(hashes[i])
  }
})

test('Fillet: Ctrl+A arms only the object under the cursor, not every object', async ({ page }) => {
  await setup(page)
  const a = await page.evaluate(() => window.__hew_test!.drawBox([0, 0, 0], [2, 2, 0], 1))
  const b = await page.evaluate(() => window.__hew_test!.drawBox([3, 0, 0], [5, 2, 0], 1))
  await page.evaluate((a) => window.__hew_test!.selectObjects([a]), a)
  await page.keyboard.press('Shift+F')
  await moveToWorld(page, [4, 1, 1])
  await page.waitForTimeout(150)
  await page.keyboard.press('ControlOrMeta+a')
  await page.keyboard.type('3')
  await page.keyboard.press('Enter')
  await page.waitForTimeout(200)
  expect((await features(page, b)).filter((r) => r.kind === 'fillet').length).toBeGreaterThan(0)
  expect(await features(page, a)).toHaveLength(0)
})

test('Fillet: a Ctrl+Alt chord (precision snapping) keeps the profile; a bare Alt tap swaps it; 8s is confirmed', async ({ page }) => {
  await setup(page)
  await page.evaluate(() => window.__hew_test!.drawBox([0, 0, 0], [2, 2, 0], 1))
  await page.keyboard.press('Shift+F')
  const round = page.getByText('Click an edge or a face to round it', { exact: false })
  await expect(round).toBeVisible()
  // The chord, released either way round, is not an Alt tap.
  await page.keyboard.down('Control')
  await page.keyboard.down('Alt')
  await page.keyboard.up('Alt')
  await page.keyboard.up('Control')
  await expect(round).toBeVisible()
  await page.keyboard.down('Control')
  await page.keyboard.down('Alt')
  await page.keyboard.up('Control')
  await page.keyboard.up('Alt')
  await expect(round).toBeVisible()
  // A bare tap still swaps.
  await page.keyboard.press('Alt')
  await expect(page.getByText('Click an edge or a face to chamfer it', { exact: false })).toBeVisible()
  await page.keyboard.press('Alt')
  await expect(round).toBeVisible()
  // A typed facet count is confirmed in the status line while the pick stays armed.
  await clickWorld(page, [1, 0.03, 1])
  await page.keyboard.type('8s')
  await page.keyboard.press('Enter')
  await expect(page.getByText('Facets set to 8.')).toBeVisible()
})

test('Fillet: after a swept blend commits, the refusal text and the radius readout are gone', async ({ page }, info) => {
  await setup(page)
  await page.evaluate(() => window.__hew_test!.setCamera({
    position: [0.5, 0.9, 0.9], target: [0.5, -0.4, 0.4], up: [0, 0, 1], fovDeg: 45,
  }))
  // `setCamera` leaves the camera's matrices stale until the next render, so
  // `worldToScreen` below would project through the previous pose on a busy
  // machine. Yield to the render loop first.
  await settleFrame(page)
  const h = await page.evaluate(() => {
    const t = window.__hew_test!
    const a = t.drawCircle([0.5, -0.5, 0], 0.1, 32)
    const pipe = t.extrudeRegion(a.sketch, a.region, 0.8)
    const b = t.drawCircle([0.5, 0.4, 0], 0.07, 32)
    const branch = t.extrudeRegion(b.sketch, b.region, 0.5)
    t.rotateObject(branch, 90, [1, 0, 0])
    return t.boolean(0, pipe, branch)
  })
  await page.evaluate((h) => window.__hew_test!.selectObjects([h]), h)
  await page.keyboard.press('Shift+F')
  // The selection armed every sharp edge of the tee; Esc drops that, then the
  // junction loop is picked on its own and sized by typing.
  await page.keyboard.press('Escape')
  await moveToWorld(page, [0.533, -0.4056, 0.4617])
  await page.waitForTimeout(150)
  await page.mouse.down()
  await page.mouse.up()
  await page.waitForTimeout(250)
  // Armed on the junction loop: the handle and its value are up, the pointer
  // sizes nothing.
  await page.mouse.move(900, 90, { steps: 8 })
  await page.waitForTimeout(250)
  await shot(page, info, '11-junction-armed')
  await page.keyboard.type('30')
  await page.keyboard.press('Enter')
  await page.waitForTimeout(250)
  await shot(page, info, '12-junction-committed')
  await page.mouse.move(905, 95, { steps: 3 })
  await page.waitForTimeout(250)
  for (const v of ['10', '20', '50']) {
    await page.keyboard.type(v)
    await page.keyboard.press('Enter')
    await page.waitForTimeout(250)
    await shot(page, info, `13-retype-${v}`)
  }
  expect((await features(page, h)).length).toBeGreaterThan(0)
  await expect(page.getByText("Can't blend this corner", { exact: false })).toHaveCount(0)
  await expect(page.getByText('Radius', { exact: true })).toHaveCount(0)
})

/** The rail's checked radio is the active tool. */
const activeTool = (page: Page): Promise<string> =>
  page.locator('[role="radio"][aria-checked="true"]').first().getAttribute('aria-label').then(
    (l) => l ?? '',
  )

/** After a commit the keyboard must be the app's again: Space resets to
 *  Select, then a bare letter picks its tool. */
async function expectKeyboardFree(page: Page, label: string): Promise<void> {
  await page.keyboard.press(' ')
  await expect.poll(() => activeTool(page), { message: `${label}: Space` }).toContain('Select')
  await page.keyboard.press('Shift+F')
  await expect.poll(() => activeTool(page)).toContain('Fillet')
  await page.keyboard.press('l')
  await expect.poll(() => activeTool(page), { message: `${label}: L` }).toContain('Line')
}

test('Fillet: after a click commit and after a typed commit the keyboard is free again', async ({ page }) => {
  await setup(page)
  await page.evaluate(() => window.__hew_test!.drawBox([0, 0, 0], [2, 2, 0], 1))
  await page.keyboard.press('Shift+F')
  await clickWorld(page, [1, 0.03, 1])
  await page.waitForTimeout(150)
  await dragHandle(page, topFrontHandle(0.2), topFrontHandle(0.5))
  // A click on the handle finishes the pick.
  await clickWorld(page, topFrontHandle(0.5))
  await page.waitForTimeout(150)
  await expectKeyboardFree(page, 'after a click commit')

  await page.keyboard.press('Shift+F')
  await clickWorld(page, [1, 1.97, 1])
  await page.keyboard.type('5')
  await page.keyboard.press('Enter')
  await page.waitForTimeout(150)
  await expectKeyboardFree(page, 'after a typed commit')
})

test('Fillet: Escape from More shapes leaves the pick armed and a typed size still commits', async ({ page }) => {
  await setup(page)
  const id = await page.evaluate(() => window.__hew_test!.drawBox([0, 0, 0], [2, 2, 0], 1))
  await page.evaluate((id) => window.__hew_test!.selectObjects([id]), id)
  await expect(page.getByText('1 object')).toBeVisible()
  await page.keyboard.press('Shift+F')
  const card = page.getByRole('region', { name: 'Fillet options' })
  const trigger = card.getByRole('button', { name: /^More shapes/ })
  const menu = card.getByRole('menu', { name: 'Additional edge profiles' })
  await trigger.press('ArrowDown')
  await expect(menu).toBeVisible()
  await page.keyboard.press('Escape')
  await expect(menu).toHaveCount(0)
  await expectNoCardFocus(card)
  // Esc closed only the menu: the pick is still armed, and the next keys reach the tool.
  expect(await activeTool(page)).toContain('Fillet')
  await page.keyboard.type('10')
  await page.keyboard.press('Enter')
  await page.waitForTimeout(200)
  await expect(menu).toHaveCount(0)
  expect((await features(page, id)).filter((r) => r.kind === 'fillet').length).toBeGreaterThan(0)
})

test('Fillet options card: row help popovers are not clipped by the card body', async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 720 })
  await setup(page)
  const id = await page.evaluate(() => window.__hew_test!.drawBox([0, 0, 0], [2, 2, 0], 1))
  await page.evaluate((id) => window.__hew_test!.selectObjects([id]), id)
  await expect(page.getByText('1 object')).toBeVisible()
  await page.keyboard.press('Shift+F')
  const card = page.getByRole('region', { name: 'Fillet options' })
  for (const name of ['About Shape', 'About Facets']) {
    await card.getByRole('button', { name }).click()
    const note = page.getByRole('note')
    await expect(note).toBeVisible()
    const fit = await note.evaluate((el) => {
      const n = el.getBoundingClientRect(), c = el.closest('.tool-options-scroll')!.getBoundingClientRect()
      return { top: n.top - c.top, left: n.left - c.left, right: c.right - n.right, bottom: c.bottom - n.bottom }
    })
    expect(fit.top).toBeGreaterThanOrEqual(0)
    expect(fit.left).toBeGreaterThanOrEqual(0)
    expect(fit.right).toBeGreaterThanOrEqual(0)
    await page.keyboard.press('Escape')
    await expect(note).toHaveCount(0)
  }
})

test('Fillet: a keyboard pick of a primary shape leaves the pick armed and a typed size still commits', async ({ page }) => {
  await setup(page)
  const id = await page.evaluate(() => window.__hew_test!.drawBox([0, 0, 0], [2, 2, 0], 1))
  await page.evaluate((id) => window.__hew_test!.selectObjects([id]), id)
  await expect(page.getByText('1 object')).toBeVisible()
  await page.keyboard.press('Shift+F')
  const card = page.getByRole('region', { name: 'Fillet options' })
  const chamfer = card.getByRole('button', { name: 'Chamfer', exact: true })
  await chamfer.focus()
  await page.keyboard.press('Enter')
  await expect(chamfer).toHaveAttribute('aria-pressed', 'true')
  await expectNoCardFocus(card)
  expect(await activeTool(page)).toContain('Fillet')
  await page.keyboard.type('10')
  await page.keyboard.press('Enter')
  await page.waitForTimeout(200)
  expect((await features(page, id)).length).toBeGreaterThan(0)
})

test('Fillet: a held Enter that chose a primary shape does not auto-repeat into a commit', async ({ page }) => {
  await setup(page)
  const id = await page.evaluate(() => window.__hew_test!.drawBox([0, 0, 0], [2, 2, 0], 1))
  await page.evaluate((id) => window.__hew_test!.selectObjects([id]), id)
  await expect(page.getByText('1 object')).toBeVisible()
  await page.keyboard.press('Shift+F')
  const card = page.getByRole('region', { name: 'Fillet options' })
  const chamfer = card.getByRole('button', { name: 'Chamfer', exact: true })
  await chamfer.focus()
  // Playwright marks a second down of a held key as an auto-repeat.
  await page.keyboard.down('Enter')
  await expect(chamfer).toHaveAttribute('aria-pressed', 'true')
  await page.keyboard.down('Enter')
  await page.keyboard.down('Enter')
  await page.keyboard.up('Enter')
  await page.waitForTimeout(200)
  expect(await features(page, id)).toHaveLength(0)
  expect(await activeTool(page)).toContain('Fillet')
  // A fresh press afterwards still commits.
  await page.keyboard.press('Enter')
  await page.waitForTimeout(200)
  expect((await features(page, id)).length).toBeGreaterThan(0)
})

test('Fillet: a refused commit leaves the tool armed but not the keyboard', async ({ page }) => {
  await setup(page)
  await page.evaluate(() => window.__hew_test!.drawBox([0, 0, 0], [2, 2, 0], 1))
  await page.keyboard.press('Shift+F')
  await clickWorld(page, [1, 0.03, 1])
  await page.keyboard.type('5000')
  await page.keyboard.press('Enter')
  await page.waitForTimeout(150)
  expect(await page.evaluate(() => window.__hew_test!.getUndoDepth())).toBeLessThan(4)
  // Nothing typed any more: Space resets to Select, a letter picks its tool.
  for (let i = 0; i < 4; i++) await page.keyboard.press('Backspace')
  await page.keyboard.press('l')
  await expect.poll(() => activeTool(page)).toContain('Line')
  await page.keyboard.press('Shift+F')
  await clickWorld(page, [1, 1.97, 1])
  await page.keyboard.type('5000')
  await page.keyboard.press('Enter')
  await page.waitForTimeout(150)
  for (let i = 0; i < 4; i++) await page.keyboard.press('Backspace')
  await page.keyboard.press(' ')
  await expect.poll(() => activeTool(page)).toContain('Select')
})

test('Fillet: from an armed pick that never committed, Space and L still work; a digit after a commit retypes', async ({ page }) => {
  await setup(page)
  const id = await page.evaluate(() => window.__hew_test!.drawBox([0, 0, 0], [2, 2, 0], 1))
  await page.keyboard.press('Shift+F')
  await clickWorld(page, [1, 0.03, 1])
  // Armed and never finished: Space and a tool letter still reach the app.
  await expectKeyboardFree(page, 'armed, uncommitted')

  await page.keyboard.press('Shift+F')
  await clickWorld(page, [1, 1.97, 1])
  await page.keyboard.type('5')
  await page.keyboard.press('Enter')
  await page.waitForTimeout(150)
  await page.keyboard.type('8')
  await page.keyboard.press('Enter')
  await page.waitForTimeout(150)
  const sizes = (await features(page, id)).filter((r) => r.kind === 'fillet').map((r) => r.size)
  expect(sizes.some((s) => s !== null && Math.abs(s - 0.008) < 1e-6)).toBe(true)
})

test('Fillet: a click on another edge finishes the armed one and arms the next at the same size', async ({ page }) => {
  await setup(page)
  const id = await page.evaluate(() => window.__hew_test!.drawBox([0, 0, 0], [2, 2, 0], 1))
  await page.keyboard.press('Shift+F')
  await clickWorld(page, [1, 0.03, 1])
  await dragHandle(page, topFrontHandle(0.2), topFrontHandle(0.5))
  expect(await features(page, id)).toHaveLength(0)
  // The back edge: the first pick is committed at 0.5 and the click arms the back edge at 0.5.
  await clickWorld(page, [1, 1.97, 1])
  await page.waitForTimeout(200)
  let rows = await features(page, id)
  expect(rows).toHaveLength(1)
  expect(rows[0].size!).toBeGreaterThan(0.45)
  expect(rows[0].size!).toBeLessThan(0.55)
  const first = rows[0].size!
  await page.keyboard.press('Enter')
  await page.waitForTimeout(200)
  rows = await features(page, id)
  expect(rows).toHaveLength(2)
  expect(rows[1].size!).toBeCloseTo(first, 6)
})

test('Fillet: Shift-click collects edges on two objects, one size rounds both in one undo step', async ({ page }, info) => {
  test.setTimeout(120_000)
  await setup(page)
  const a = await page.evaluate(() => window.__hew_test!.drawBox([0, 0, 0], [2, 2, 0], 1))
  const b = await page.evaluate(() => window.__hew_test!.drawBox([3, 0, 0], [5, 2, 0], 1))
  const h0 = await hash(page)
  const d0 = await depth(page)

  await page.keyboard.press('Shift+F')
  await page.keyboard.down('Shift')
  await clickWorld(page, [1, 0.03, 1])
  await clickWorld(page, [4, 0.03, 1])
  await page.keyboard.up('Shift')
  await expect(page.getByText(/2 edges picked/)).toBeVisible()
  await shot(page, info, 'x1-two-objects-collected')

  await page.keyboard.type('20')
  await page.keyboard.press('Enter')
  await page.waitForTimeout(250)
  expect((await features(page, a)).length).toBe(1)
  expect((await features(page, b)).length).toBe(1)
  expect(await depth(page)).toBe(d0 + 1)
  await shot(page, info, 'x2-both-rounded')

  await page.evaluate(() => window.__hew_test!.undo())
  expect(await hash(page)).toBe(h0)
  expect(await features(page, a)).toHaveLength(0)
  expect(await features(page, b)).toHaveLength(0)
})

test('Fillet: a swept junction round on a pipe tee resizes from its band and Delete gives the sharp junction back', async ({ page }, info) => {
  // A tee's junction rounds as a rolling-ball (swept) blend. It stays a
  // fillet you can edit: hover the band, click it, type a new size; hover
  // it again and press Delete to get the sharp junction back (D-228).
  test.setTimeout(180_000)
  await setup(page)
  await page.evaluate(() => window.__hew_test!.setCamera({
    position: [0.5, 0.9, 0.9], target: [0.5, -0.4, 0.4], up: [0, 0, 1], fovDeg: 30,
  }))
  await settleFrame(page)
  const tee = await page.evaluate(() => {
    const t = window.__hew_test!
    const a = t.drawCircle([0.5, -0.5, 0], 0.1, 32)
    const pipe = t.extrudeRegion(a.sketch, a.region, 0.8)
    const b = t.drawCircle([0.5, 0.4, 0], 0.07, 32)
    const branch = t.extrudeRegion(b.sketch, b.region, 0.5)
    t.rotateObject(branch, 90, [1, 0, 0])
    return t.boolean(0, pipe, branch)
  })
  const sorted = (vs: [number, number, number][]) =>
    vs.map((v) => v.map((c) => c.toFixed(6)).join(',')).sort()
  const sharp = sorted(await page.evaluate((id) => window.__hew_test!.getObjectVertices(id), tee))
  await shot(page, info, 's1-sharp-junction')

  // Round the junction loop at 20 mm with real pointer and keys.
  await page.keyboard.press('Shift+F')
  await moveToWorld(page, [0.533, -0.4056, 0.4617])
  await page.waitForTimeout(150)
  await page.mouse.down()
  await page.mouse.up()
  await page.waitForTimeout(250)
  await page.keyboard.type('20')
  await page.keyboard.press('Enter')
  await page.waitForTimeout(400)
  let rows = await features(page, tee)
  expect(rows).toHaveLength(1)
  expect(rows[0].intact).toBe(true)
  expect(rows[0].size!).toBeCloseTo(0.02, 9)
  await page.mouse.move(900, 90, { steps: 4 })
  await page.waitForTimeout(200)
  await shot(page, info, 's2-rounded-20mm')

  // The band at the top of the junction: the round's arc between the main
  // pipe's wall (y = -0.4 at x = 0.5) and the branch's top (z = 0.47), its
  // 45 degree point.
  const bandAt = (r: number): [number, number, number] => {
    const k = r * (1 - Math.SQRT1_2)
    return [0.5, -0.4 + k, 0.47 + k]
  }
  await page.keyboard.press('Escape')
  await moveToWorld(page, bandAt(0.02))
  await page.waitForTimeout(200)
  await expect(page.getByText('Click to resize this fillet', { exact: false })).toBeVisible()
  await shot(page, info, 's3-hover-band')
  await page.mouse.down()
  await page.mouse.up()
  await page.waitForTimeout(250)
  await expect(page.getByText('Drag the handle or type a size', { exact: false })).toBeVisible()
  await page.keyboard.type('10')
  await page.keyboard.press('Enter')
  await page.waitForTimeout(400)
  rows = await features(page, tee)
  expect(rows).toHaveLength(1)
  expect(rows[0].intact).toBe(true)
  expect(rows[0].size!).toBeCloseTo(0.01, 9)
  await page.mouse.move(900, 90, { steps: 4 })
  await page.waitForTimeout(200)
  await shot(page, info, 's4-resized-10mm')

  // Hover the band again and press Delete: the sharp junction comes back.
  await page.keyboard.press('Escape')
  await moveToWorld(page, bandAt(0.01))
  await page.waitForTimeout(200)
  await expect(page.getByText('Click to resize this fillet', { exact: false })).toBeVisible()
  await page.keyboard.press('Delete')
  await page.waitForTimeout(400)
  expect(await features(page, tee)).toHaveLength(0)
  expect(sorted(await page.evaluate((id) => window.__hew_test!.getObjectVertices(id), tee))).toEqual(sharp)
  await page.mouse.move(900, 90, { steps: 4 })
  await page.waitForTimeout(200)
  await shot(page, info, 's5-deleted')

  // Undo brings the 10 mm round back, still editable.
  await page.evaluate(() => window.__hew_test!.undo())
  rows = await features(page, tee)
  expect(rows).toHaveLength(1)
  expect(rows[0].intact).toBe(true)
  expect(rows[0].size!).toBeCloseTo(0.01, 9)
})

test('Fillet: a changed fillet offers the resize on hover, refuses on the click, and says why on the next hover', async ({ page }) => {
  await setup(page)
  const id = await page.evaluate(() => window.__hew_test!.drawBox([0, 0, 0], [2, 2, 0], 1))
  // A 200 mm round on the top front edge, then a thin box subtracted through
  // the band: the cut leaves the band as ordinary geometry, so it is not intact.
  const cut = await page.evaluate((id) => {
    const h = window.__hew_test!
    h.filletEdges(id, [[1, 0, 1]], JSON.stringify({ kind: 'round', radius: 0.2, segments: 6 }))
    const cutter = h.drawBox([1.6, -0.1, 0], [1.8, 0.3, 0], 2)
    return h.boolean(1, id, cutter)
  }, id)
  const rows = await features(page, cut)
  expect(rows).toHaveLength(1)
  expect(rows[0].intact).toBe(false)
  // Straight down onto the band, so a screen point is a vertical ray.
  await page.evaluate(() => window.__hew_test!.setCamera({
    position: [1, 0.1, 6], target: [1, 0.1, 0], up: [0, 1, 0], fovDeg: 30,
  }))
  await settleFrame(page)
  await page.keyboard.press('Shift+F')
  await moveToWorld(page, [1, 0.1, 0])
  await page.waitForTimeout(150)
  // The hover checks nothing, so it offers the edit.
  await expect(page.getByText('Click to resize this fillet', { exact: false })).toBeVisible()
  await page.mouse.down()
  await page.mouse.up()
  await expect(page.getByText("This fillet has been changed and can't be edited", { exact: false })).toBeVisible()
  await expect(page.getByText('Drag the handle or type a size', { exact: false })).toHaveCount(0)
  // The click found it changed: the hover now says so.
  await moveToWorld(page, [1.1, 0.1, 0])
  await page.waitForTimeout(150)
  await expect(page.getByText('A later edit changed this fillet', { exact: false })).toBeVisible()
  // Undo the cut: the fillet is editable again, and a click opens it.
  await page.evaluate(() => window.__hew_test!.undo())
  expect((await page.evaluate((args) => window.__hew_test!.blendFeature(args.id, args.blend), { id, blend: rows[0].id }))!.intact).toBe(true)
  await moveToWorld(page, [1, 0.1, 0])
  await page.waitForTimeout(150)
  await expect(page.getByText('Click to resize this fillet', { exact: false })).toBeVisible()
  await page.mouse.down()
  await page.mouse.up()
  await expect(page.getByText('Drag the handle or type a size', { exact: false })).toBeVisible()
})

test('Fillet: an end-radius grip dragged with the mouse is placed on release and the round commits', async ({ page }, info) => {
  test.setTimeout(90_000)
  await setup(page)
  const id = await page.evaluate(() => window.__hew_test!.drawBox([0, 0, 0], [2, 2, 0], 1))
  // Close in on the far end of the edge, so a short drag of the grip is
  // well over the few pixels that tell a drag from a click.
  await page.evaluate(() => window.__hew_test!.setCamera({
    position: [4, -2.5, 2.5], target: [1.5, 0, 1], up: [0, 0, 1], fovDeg: 30,
  }))
  await settleFrame(page)
  await page.keyboard.press('Shift+F')
  await moveToWorld(page, [1, 0.03, 1])
  await page.waitForTimeout(150)
  await clickWorld(page, [1, 0.03, 1])
  await page.waitForTimeout(150)
  // Size the round to 0.3 with the handle, so the end grips stand clear of the stops.
  await page.keyboard.type('150')
  await page.waitForTimeout(MULTI_CLICK_MS + 100)
  // The far end's radius grip, out along the bisector at the end of the edge.
  const endGrip = (r: number): [number, number, number] => [2, -r / SQRT2, 1 + r / SQRT2]
  const px = (w: [number, number, number]) => page.evaluate((w) => window.__hew_test!.pixelColorAt(w), w)
  const oldBefore = await px(endGrip(0.15))
  const newBefore = await px(endGrip(0.04))
  await dragHandle(page, endGrip(0.15), endGrip(0.04))
  await shot(page, info, 'endgrip-released')
  // Placed on release: the grip now stands at the released radius (0.04) and
  // has left the radius it was picked up at (0.15).
  expect(await px(endGrip(0.04))).not.toEqual(newBefore)
  expect(await px(endGrip(0.15))).not.toEqual(oldBefore)
  // Nothing is carried any more: the status is the handle's, not the grip's.
  await expect(page.getByText('Move to set the radius here')).toHaveCount(0)
  await moveToWorld(page, [1, 1.2, 1])
  await shot(page, info, 'endgrip-away')
  await page.waitForTimeout(100)
  await expect(page.getByText('Move to set the radius here')).toHaveCount(0)
  await page.keyboard.press('Enter')
  await page.waitForTimeout(300)
  const rows = await features(page, id)
  expect(rows).toHaveLength(1)
})

test('Fillet: clicking a whole loop arms it without a refusal message first', async ({ page }, info) => {
  test.setTimeout(120_000)
  await setup(page)
  await page.evaluate(() => window.__hew_test!.setCamera({
    position: [0.5, 0.9, 0.9], target: [0.5, -0.4, 0.4], up: [0, 0, 1], fovDeg: 30,
  }))
  await settleFrame(page)
  const tee = await page.evaluate(() => {
    const t = window.__hew_test!
    const a = t.drawCircle([0.5, -0.5, 0], 0.1, 32)
    const pipe = t.extrudeRegion(a.sketch, a.region, 0.8)
    const b = t.drawCircle([0.5, 0.4, 0], 0.07, 32)
    const branch = t.extrudeRegion(b.sketch, b.region, 0.5)
    t.rotateObject(branch, 90, [1, 0, 0])
    return t.boolean(0, pipe, branch)
  })
  await page.keyboard.press('Shift+F')
  await moveToWorld(page, [0.533, -0.4056, 0.4617])
  await page.waitForTimeout(150)
  await page.mouse.down()
  await page.mouse.up()
  await page.keyboard.type('50')
  await page.keyboard.press('Enter')
  await page.waitForTimeout(500)
  await page.evaluate(() => window.__hew_test!.undo())
  await page.keyboard.press('Escape')
  await moveToWorld(page, [0.533, -0.4056, 0.4617])
  await page.waitForTimeout(300)
  await page.mouse.down()
  await page.mouse.up()
  // The refusal text would show in the status bar or a toast for a moment.
  const seen: string[] = []
  for (let i = 0; i < 12; i++) {
    seen.push(await page.locator('body').innerText())
    await page.waitForTimeout(60)
  }
  await shot(page, info, 'loop-armed')
  expect(seen.some((t) => t.includes('one at a time'))).toBe(false)
  await page.keyboard.type('20')
  await page.keyboard.press('Enter')
  await page.waitForTimeout(400)
  expect(await features(page, tee)).toHaveLength(1)
})

test('Fillet options card: activation, untouched commit, Alt and switching tools', async ({ page }, info) => {
  await setup(page)
  const id = await page.evaluate(() => window.__hew_test!.drawBox([0, 0, 0], [2, 2, 0], 1))
  await page.evaluate((id) => window.__hew_test!.selectObjects([id]), id)
  await expect(page.getByText('1 object')).toBeVisible()
  await page.keyboard.press('Shift+F')
  const card = page.getByRole('region', { name: 'Fillet options' })
  await expect(card).toBeVisible()
  await expect(card.getByRole('radiogroup', { name: 'Corners' })).toBeVisible()
  await page.keyboard.type('10')
  await page.keyboard.press('Enter')
  await expect.poll(async () => (await features(page, id)).length).toBeGreaterThan(0)
  await page.keyboard.press('Alt')
  await expect(card.getByRole('button', { name: 'Chamfer', exact: true })).toHaveAttribute('aria-pressed', 'true')
  await expect(card.getByRole('textbox', { name: 'Facets' })).toHaveCount(0)
  await page.keyboard.press('Alt')
  await expect(card.getByRole('textbox', { name: 'Facets' })).toBeVisible()
  await shot(page, info, 'tool-options-card')
  await page.getByRole('radio', { name: 'Line', exact: true }).click()
  await expect(card).toHaveCount(0)
})

test('Fillet options card: field keys leave the pick armed and pointer-over-card typing sizes it', async ({ page }) => {
  await setup(page)
  const id = await page.evaluate(() => window.__hew_test!.drawBox([0, 0, 0], [2, 2, 0], 1))
  await page.evaluate((id) => window.__hew_test!.selectObjects([id]), id)
  await expect(page.getByText('1 object')).toBeVisible()
  await page.keyboard.press('Shift+F')
  const card = page.getByRole('region', { name: 'Fillet options' })
  const field = card.getByRole('textbox', { name: 'Facets' })
  await field.click()
  await page.keyboard.type('12')
  await expect(field).toHaveValue('12')
  expect(await features(page, id)).toHaveLength(0)
  await page.keyboard.press('Escape')
  await expect(field).toHaveValue('')
  await expect(field).not.toBeFocused()
  // The pick is still armed: its three-way options remain visible.
  await expect(card.getByRole('radiogroup', { name: 'Corners' })).toBeVisible()
  await card.getByRole('radio', { name: 'Mitered', exact: true }).click()
  await card.getByRole('button', { name: 'Chamfer', exact: true }).click()
  await expect(card.getByRole('radio', { name: 'Flat' })).toBeVisible()
  await card.getByRole('radio', { name: 'Flat' }).click()
  await card.getByRole('button', { name: 'Round', exact: true }).click()
  await field.click()
  await field.fill('8')
  await page.keyboard.press('Enter')
  await expect(field).not.toBeFocused()
  await field.click()
  await field.fill('16')
  await card.getByRole('button', { name: 'Round', exact: true }).click()
  await expect(field).toHaveValue('16')
  await expect(field).not.toBeFocused()
  await card.hover()
  await page.keyboard.type('10')
  await expect(page.getByTestId('measurement-box')).toContainText('10')
  await page.keyboard.press('Enter')
  await expect.poll(async () => (await features(page, id)).length).toBeGreaterThan(0)
})

test('Fillet options card: collapse, rail positioning and dock centering at 1280 pixels', async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 900 })
  await setup(page)
  await page.keyboard.press('Shift+F')
  const card = page.getByRole('region', { name: 'Fillet options' })
  const dock = page.getByTestId('contextual-dock')
  const before = await card.boundingBox()
  expect(before).not.toBeNull()
  // The dock stays centered in the viewport while the card is showing.
  const withCard = await dock.evaluate((el) => {
    const viewport = (el as HTMLElement).offsetParent!.getBoundingClientRect()
    const rect = el.getBoundingClientRect()
    return rect.x + rect.width / 2 - (viewport.x + viewport.width / 2)
  })
  expect(Math.abs(withCard)).toBeLessThanOrEqual(1)
  await page.getByRole('button', { name: 'Compact tool rail', exact: true }).click()
  const narrow = await card.boundingBox()
  expect(narrow!.x).toBeLessThan(before!.x)
  await card.getByRole('button', { name: 'Collapse Fillet options' }).click()
  await expect(card.getByText('Shape', { exact: true })).not.toBeVisible()
  await page.getByRole('radio', { name: 'Line', exact: true }).click()
  await expect(card).toHaveCount(0)
  const centered = await dock.evaluate((el) => {
    const viewport = (el as HTMLElement).offsetParent!.getBoundingClientRect()
    const rect = el.getBoundingClientRect()
    return { actual: rect.x + rect.width / 2, expected: viewport.x + viewport.width / 2 }
  })
  expect(centered.actual).toBeCloseTo(centered.expected, 0)
  await page.keyboard.press('Shift+F')
  await expect(card.getByRole('button', { name: 'Expand Fillet options' })).toBeVisible()
  await card.getByRole('button', { name: 'Expand Fillet options' }).click()
  await expect(card.getByText('Shape', { exact: true })).toBeVisible()
})


/** The dock's geometry relative to the viewport container it is centered in. */
async function dockGeometry(page: Page) {
  return page.getByTestId('contextual-dock').evaluate(el => {
    const parent = (el as HTMLElement).offsetParent!.getBoundingClientRect()
    const r = el.getBoundingClientRect()
    const tops = Array.from(el.children).map(child => Math.round(child.getBoundingClientRect().top))
    return { left: r.left, right: r.right, top: r.top, width: r.width, height: r.height,
      centerDelta: r.left + r.width / 2 - (parent.left + parent.width / 2), rows: new Set(tops).size }
  })
}

for (const [width, height] of [[1024, 700], [1280, 720], [1600, 1000]]) {
  test(`Fillet options card: the dock stays centered, one row and unmoved at ${width}x${height}`, async ({ page }) => {
    await page.setViewportSize({ width, height })
    await setup(page)
    const id = await page.evaluate(() => window.__hew_test!.drawBox([0, 0, 0], [2, 2, 0], 1))
    await page.evaluate((id) => window.__hew_test!.selectObjects([id]), id)
    await expect(page.getByText('1 object')).toBeVisible()
    await expect(page.getByTestId('contextual-dock')).toHaveAttribute('data-dock-context', 'object')
    await expect(page.getByRole('region', { name: 'Fillet options' })).toHaveCount(0)
    const without = await dockGeometry(page)
    expect(Math.abs(without.centerDelta)).toBeLessThanOrEqual(1)
    expect(without.rows).toBe(1)
    await page.keyboard.press('Shift+F')
    await expect(page.getByRole('region', { name: 'Fillet options' })).toBeVisible()
    const withCard = await dockGeometry(page)
    expect(Math.abs(withCard.centerDelta)).toBeLessThanOrEqual(1)
    expect(withCard.rows).toBe(1)
    for (const key of ['left', 'right', 'top', 'width', 'height'] as const) {
      expect(withCard[key]).toBeCloseTo(without[key], 0)
    }
  })
}

test('Fillet options card: where it overlaps the dock, the card is on top and takes the pointer', async ({ page }, info) => {
  await page.setViewportSize({ width: 1024, height: 700 })
  await setup(page)
  const id = await page.evaluate(() => window.__hew_test!.drawBox([0, 0, 0], [2, 2, 0], 1))
  await page.evaluate((id) => window.__hew_test!.selectObjects([id]), id)
  await expect(page.getByText('1 object')).toBeVisible()
  await page.keyboard.press('Shift+F')
  const card = page.getByRole('region', { name: 'Fillet options' })
  await expect(card).toBeVisible()
  const cb = (await card.boundingBox())!, db = (await page.getByTestId('contextual-dock').boundingBox())!
  // Narrow enough that the two collide; if this ever stops overlapping, the test must say so.
  const left = Math.max(cb.x, db.x), right = Math.min(cb.x + cb.width, db.x + db.width)
  const top = Math.max(cb.y, db.y), bottom = Math.min(cb.y + cb.height, db.y + db.height)
  expect(right - left).toBeGreaterThan(8)
  expect(bottom - top).toBeGreaterThan(8)
  const hit = await page.evaluate(([x, y]) => {
    const el = document.elementFromPoint(x, y)
    return { inCard: el?.closest('[data-testid="tool-options-card"]') != null, inDock: el?.closest('[data-testid="contextual-dock"]') != null }
  }, [(left + right) / 2, (top + bottom) / 2])
  expect(hit).toEqual({ inCard: true, inDock: false })
  await shot(page, info, 'card-over-dock')
})

test.describe('Fillet responsive dock acceptance', () => {
  test.use({ deviceScaleFactor: 1.8 })
  for (const [width, height] of [[1280, 720], [1600, 1000]]) {
    test(`controls, measurement clearance and recentering with the dock centered at ${width}x${height}`, async ({ page }) => {
      await page.setViewportSize({ width, height })
      await setup(page)
      const id = await page.evaluate(() => window.__hew_test!.drawBox([0, 0, 0], [2, 2, 0], 1))
      await page.evaluate((id) => window.__hew_test!.selectObjects([id]), id)
      await expect(page.getByText('1 object')).toBeVisible()
      await page.keyboard.press('Shift+F')
      const card = page.getByRole('region', { name: 'Fillet options' })
      const dock = page.getByTestId('contextual-dock')
      const tray = page.getByRole('complementary', { name: 'Tray', exact: true })
      await expect(tray).toBeVisible()
      await page.keyboard.type('10')
      await expect(page.getByTestId('measurement-box')).toBeVisible()
      const cb = (await card.boundingBox())!, db = (await dock.boundingBox())!, tb = (await tray.boundingBox())!
      const viewport = await dock.evaluate(el => (el as HTMLElement).offsetParent!.getBoundingClientRect().toJSON())
      expect(cb.x).toBeCloseTo(viewport.x + 16, 0)
      expect(cb.y + cb.height).toBeCloseTo(viewport.y + viewport.height - 16, 0)
      expect(cb.width).toBe(240)
      expect(db.x + db.width).toBeLessThan(tb.x)
      expect(cb.y).toBeGreaterThanOrEqual(0)
      const actions = dock.getByRole('button')
      expect(await actions.count()).toBe(9)
      await expect(dock.getByRole('button', { name: 'Lock', exact: true })).toBeVisible()
      for (const button of await actions.all()) {
        const r = (await button.boundingBox())!
        expect(r.x).toBeGreaterThanOrEqual(db.x)
        expect(r.x + r.width).toBeLessThanOrEqual(db.x + db.width)
        expect(r.y + r.height).toBeLessThanOrEqual(db.y + db.height)
        // Where the card overlaps the dock it is drawn over it, by design.
        const underCard = r.x < cb.x + cb.width && r.x + r.width > cb.x && r.y < cb.y + cb.height && r.y + r.height > cb.y
        if (!underCard && await button.isEnabled()) await button.click({ trial: true })
      }
      const measurement = page.getByTestId('measurement-box')
      await expect(measurement).toBeVisible()
      await expect.poll(async () => {
        const m = (await measurement.boundingBox())!, d = (await dock.boundingBox())!
        return Math.max(m.x - (d.x + d.width), d.y - (m.y + m.height))
      }).toBeGreaterThanOrEqual(11)
      await page.emulateMedia({ reducedMotion: 'reduce' })
      await expect.poll(() => dock.evaluate(el => getComputedStyle(el).transitionDuration)).toBe('0s')
      await expect(card.getByRole('button', { name: 'Collapse Fillet options' })).toBeVisible()
      await page.getByRole('radio', { name: 'Line', exact: true }).click()
      await expect(card).toHaveCount(0)
      const center = await dock.evaluate(el => {
        const p = (el as HTMLElement).offsetParent!.getBoundingClientRect(), r = el.getBoundingClientRect()
        return { actual: r.x + r.width / 2, expected: p.x + p.width / 2 }
      })
      expect(center.actual).toBeCloseTo(center.expected, 0)
    })
  }
})


test('Fillet acceptance: keyboard profile choices leave the operation armed', async ({ page }) => {
  await setup(page)
  const id = await page.evaluate(() => window.__hew_test!.drawBox([0, 0, 0], [2, 2, 0], 1))
  await page.evaluate((id) => window.__hew_test!.selectObjects([id]), id)
  await expect(page.getByText('1 object')).toBeVisible()
  await page.keyboard.press('Shift+F')
  const card = page.getByRole('region', { name: 'Fillet options' })
  const chamfer = card.getByRole('button', { name: 'Chamfer', exact: true })
  await chamfer.focus()
  await page.keyboard.press('Enter')
  await expect(chamfer).toHaveAttribute('aria-pressed', 'true')
  expect(await features(page, id)).toHaveLength(0)
  await expect(card.getByRole('radiogroup', { name: 'Corners' })).toBeVisible()
})

test('Fillet specification: original menu, collapse persistence and card-only settings', async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 720 })
  await setup(page)
  await page.keyboard.press('Shift+F')
  const card = page.getByRole('region', { name: 'Fillet options' })
  await expect(card.getByRole('slider')).toHaveCount(0)
  await expect(card.getByRole('button', { name: 'Apply Fillet', exact: true })).toHaveCount(0)
  await expect(card.getByRole('button', { name: 'Cancel', exact: true })).toHaveCount(0)
  await expect(card.getByRole('textbox')).toHaveCount(1)
  const more = card.getByRole('button', { name: /^More shapes/ })
  await more.focus()
  await page.keyboard.press('Enter')
  const menu = card.getByRole('menu')
  await expect(menu).toBeVisible()
  const rect = (await menu.boundingBox())!
  expect(rect.y).toBeGreaterThanOrEqual(0)
  await menu.getByRole('menuitemradio', { name: /^Ogee\b/ }).click()
  await expect(more).toContainText('Ogee')
  // Choosing a profile closes the menu.
  await expect(menu).toHaveCount(0)
  await more.click()
  await expect(menu.getByRole('menuitemradio', { name: /^Ogee\b/ })).toHaveAttribute('aria-checked', 'true')
  await card.getByRole('button', { name: 'Collapse Fillet options' }).click()
  await expect(card.getByText('Shape', { exact: true })).not.toBeVisible()
  await expect(card.getByRole('button', { name: 'About Fillet' })).toBeVisible()
  await page.getByRole('radio', { name: 'Line', exact: true }).click()
  await expect(card).toHaveCount(0)
  await page.keyboard.press('Shift+F')
  await expect(card.getByRole('button', { name: 'Expand Fillet options' })).toBeVisible()
  await card.getByRole('button', { name: 'Expand Fillet options' }).click()
  await expect(card.getByText('Shape', { exact: true })).toBeVisible()
  // The existing Shift+F command explicitly prepares Round (toolActions.ts).
  await expect(card.getByRole('button', { name: 'Round', exact: true })).toHaveAttribute('aria-pressed', 'true')
  await expect(more).toHaveText('More shapes')
  // Keyboard collapse must also close an open menu, without leaving hidden key listeners.
  await more.focus()
  await page.keyboard.press('Enter')
  await expect(menu).toBeVisible()
  await card.getByRole('button', { name: 'Collapse Fillet options' }).focus()
  await page.keyboard.press('Enter')
  await card.getByRole('button', { name: 'Expand Fillet options' }).focus()
  await page.keyboard.press('Enter')
  await expect(menu).toHaveCount(0)
})

test('Fillet presentation: chevron animates upward, is height bounded, and respects reduced motion', async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 720 })
  await setup(page)
  await page.keyboard.press('Shift+F')
  const card = page.getByRole('region', { name: 'Fillet options' })
  const content = card.locator('.tool-options-content')
  const expanded = (await card.boundingBox())!
  const transition = await content.evaluate(el => getComputedStyle(el).transitionDuration.split(',')[0])
  expect(transition).toBe('0.22s')
  await card.getByRole('button', { name: 'Collapse Fillet options' }).click()
  await expect(content).toHaveAttribute('aria-hidden', 'true')
  await expect(card.getByText('Shape', { exact: true })).not.toBeVisible()
  const collapsed = (await card.boundingBox())!
  expect(collapsed.height).toBeLessThan(expanded.height)
  expect(collapsed.y + collapsed.height).toBeCloseTo(expanded.y + expanded.height, 0)
  await card.getByRole('button', { name: 'Expand Fillet options' }).click()
  await expect.poll(async () => (await card.boundingBox())!.height).toBeCloseTo(expanded.height, 0)
  await page.setViewportSize({ width: 1280, height: 320 })
  const body = card.locator('.tool-options-scroll')
  const bounds = (await card.boundingBox())!
  expect(bounds.y).toBeGreaterThanOrEqual(0)
  expect(await body.evaluate(el => el.scrollHeight > el.clientHeight)).toBe(true)
  await page.emulateMedia({ reducedMotion: 'reduce' })
  await expect.poll(() => content.evaluate(el => getComputedStyle(el).transitionDuration)).toBe('0s')
  await card.getByRole('button', { name: 'Collapse Fillet options' }).click()
  await expect(card.getByText('Shape', { exact: true })).not.toBeVisible()
})

test.describe('More Shapes integrated menu', () => {
  test.use({ deviceScaleFactor: 1.8 })
  for (const [width, height] of [[1280, 720], [1600, 900], [1280, 480]]) {
    test(`bounds, readable profiles and focus at ${width}x${height}`, async ({ page }, info) => {
      await page.setViewportSize({ width, height })
      await page.addInitScript(() => localStorage.setItem('hew.settings.theme', 'dark'))
      await setup(page)
      const id = await page.evaluate(() => window.__hew_test!.drawBox([0, 0, 0], [2, 2, 0], 1))
      await page.evaluate(id => window.__hew_test!.selectObjects([id]), id)
      await expect(page.getByText('1 object')).toBeVisible()
      await page.keyboard.press('Shift+F')
      const card = page.getByRole('region', { name: 'Fillet options' })
      const trigger = card.getByRole('button', { name: /^More shapes/ })
      const before = (await card.boundingBox())!
      const mainControls = [
        card.getByRole('group', { name: 'Quick edge shape' }),
        card.getByRole('textbox', { name: 'Facets' }),
        card.getByRole('radiogroup', { name: 'Corners' }),
      ]
      const mainBounds = await Promise.all(mainControls.map(control => control.boundingBox()))
      const expectMainControlsFixed = async (): Promise<void> => {
        for (const [index, control] of mainControls.entries()) {
          const bounds = (await control.boundingBox())!
          expect(bounds.x).toBeCloseTo(mainBounds[index]!.x, 0)
          expect(bounds.y).toBeCloseTo(mainBounds[index]!.y, 0)
          expect(bounds.width).toBeCloseTo(mainBounds[index]!.width, 0)
          expect(bounds.height).toBeCloseTo(mainBounds[index]!.height, 0)
        }
      }
      await shot(page, info, 'menu-closed')
      await trigger.press('ArrowDown')
      const menu = page.getByRole('menu', { name: 'Additional edge profiles' })
      const ogee = menu.getByRole('menuitemradio', { name: 'Ogee', exact: true })
      await expect(ogee).toBeFocused()
      await expect(menu.getByRole('menuitemradio')).toHaveCount(7)
      // Wait for the real CSS transition before checking its final bounds.
      await expect.poll(() => card.locator('.fillet-profile-expansion').evaluate(el => el.getAnimations().length)).toBe(0)
      const after = (await card.boundingBox())!
      expect(after.y + after.height).toBeCloseTo(before.y + before.height, 0)
      expect(after.y).toBeLessThan(before.y)
      expect(after.width).toBe(240)
      if (height >= 720) await expectMainControlsFixed()
      const viewport = await card.evaluate(el => (el as HTMLElement).offsetParent!.getBoundingClientRect().toJSON() as { left: number; right: number; top: number; bottom: number })
      expect(after.y).toBeGreaterThanOrEqual(viewport.top + 16)
      expect(after.y + after.height).toBeLessThanOrEqual(viewport.bottom - 16)
      expect(await card.evaluate(el => el.scrollWidth <= el.clientWidth)).toBe(true)
      const layout = await menu.evaluate(el => {
        const grid = el.querySelector<HTMLElement>('.fillet-profile-choices')!
        return {
          columns: getComputedStyle(grid).gridTemplateColumns.split(' ').length,
          available: grid.clientWidth,
          noOverflow: el.scrollWidth <= el.clientWidth,
          labelsReadable: Array.from(el.querySelectorAll<HTMLElement>('.fillet-profile-label')).every(label => label.scrollWidth <= label.clientWidth && getComputedStyle(label).textOverflow !== 'ellipsis'),
          scrolls: el.scrollHeight > el.clientHeight || (() => { const body = el.closest('[data-testid="tool-options-card"]')!.querySelector('.tool-options-scroll')!; return body.scrollHeight > body.clientHeight })(),
        }
      })
      expect(layout.columns).toBe(layout.available >= 204 ? 2 : 1)
      expect(layout.noOverflow).toBe(true)
      expect(layout.labelsReadable).toBe(true)
      if (height === 480) expect(layout.scrolls).toBe(true)
      await card.getByRole('radiogroup', { name: 'Corners' }).scrollIntoViewIfNeeded()
      await expect(card.getByRole('radiogroup', { name: 'Corners' })).toBeInViewport({ ratio: 0.99 })
      await ogee.scrollIntoViewIfNeeded()
      await expect(ogee).toBeInViewport({ ratio: 0.99 })
      expect((await ogee.boundingBox())!.y).toBeGreaterThanOrEqual((await menu.boundingBox())!.y)
      await shot(page, info, 'menu-open')
      await page.keyboard.press('ArrowRight')
      await expect(menu.getByRole('menuitemradio', { name: 'Roman ogee', exact: true })).toBeFocused()
      await page.keyboard.press('End')
      await expect(menu.getByRole('menuitemradio', { name: 'Cavetto', exact: true })).toBeFocused()
      await expect(menu.getByRole('menuitemradio', { name: 'Cavetto', exact: true })).toBeInViewport({ ratio: 0.99 })
      await page.keyboard.press('Home')
      await expect(ogee).toBeFocused()
      if (height >= 720) {
        // Compare opening and closing with the same profile and armed pick.
        // Selecting a different profile may legitimately change conditional rows.
        await page.keyboard.press('Escape')
        await expect.poll(() => card.locator('.fillet-profile-expansion').evaluate(el => el.getBoundingClientRect().height)).toBe(0)
        await expectMainControlsFixed()
        await trigger.press('ArrowDown')
        await expect(ogee).toBeFocused()
        await expect.poll(() => card.locator('.fillet-profile-expansion').evaluate(el => el.getAnimations().length)).toBe(0)
        await expectMainControlsFixed()
      }
      // Choosing a profile closes the menu and hands the keyboard back to the tool.
      await page.keyboard.press('Enter')
      await expect(menu).toHaveCount(0)
      await expectNoCardFocus(card)
      await expect(trigger).toContainText('Ogee')
      await trigger.press('ArrowDown')
      await expect(ogee).toBeFocused()
      await expect(ogee).toHaveAttribute('aria-checked', 'true')
      // Saving becomes available without reopening the profile library.
      await ogee.press('End')
      await expect(menu.getByRole('menuitem', { name: 'Save profile…' })).toBeFocused()
      await expect(menu.getByRole('menuitem', { name: 'Save profile…' })).toBeEnabled()
      await page.keyboard.press('Escape')
      await expect(menu).toHaveCount(0)
      await expectNoCardFocus(card)
      await expect.poll(() => card.locator('.fillet-profile-expansion').evaluate(el => el.getBoundingClientRect().height)).toBe(0)
      await trigger.press('ArrowDown')
      await card.getByRole('button', { name: 'About Fillet' }).click()
      await expect(menu).toHaveCount(0)
      await card.getByRole('button', { name: 'About Fillet' }).click()
      await trigger.press('ArrowDown')
      await page.getByRole('radio', { name: 'Line', exact: true }).click()
      await expect(card).toHaveCount(0)
    })
  }

  test('opening, closing, interrupted dismissal and reduced motion', async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 720 })
    await setup(page)
    const id = await page.evaluate(() => window.__hew_test!.drawBox([0, 0, 0], [2, 2, 0], 1))
    await page.evaluate(id => window.__hew_test!.selectObjects([id]), id)
    await expect(page.getByText('1 object')).toBeVisible()
    await page.keyboard.press('Shift+F')
    const card = page.getByRole('region', { name: 'Fillet options' })
    await expect(card.getByRole('radiogroup', { name: 'Corners' })).toBeVisible()
    const trigger = card.getByRole('button', { name: /^More shapes/ })
    const expansion = card.locator('.fillet-profile-expansion')
    await expect(expansion.locator('[role="menuitemradio"]')).toHaveCount(7)
    await expect.poll(() => expansion.evaluate(el => getComputedStyle(el).transitionDuration.split(',')[0])).toBe('0.22s')
    const fixedTops = await card.evaluate(root => Array.from(root.querySelectorAll<HTMLElement>(
      '.fillet-primary-choices, .fillet-main-settings > div',
    ), element => element.getBoundingClientRect().top))
    const sample = async () => trigger.evaluate(async button => {
      const root = button.closest('[data-testid="tool-options-card"]')!
      const expansion = root.querySelector<HTMLElement>('.fillet-profile-expansion')!
      const wasOpen = expansion.dataset.open
      ;(button as HTMLButtonElement).click()
      const mainControls = Array.from(root.querySelectorAll<HTMLElement>(
        '.fillet-primary-choices, .fillet-main-settings > div',
      ))
      const frames: Array<{ height: number; bottom: number; mainTops: number[] }> = []
      await new Promise<void>((resolve, reject) => {
        const timeout = setTimeout(() => reject(new Error('Menu transition did not finish')), 5000)
        const frame = () => {
          const rect = root.getBoundingClientRect()
          frames.push({ height: rect.height, bottom: rect.bottom,
            mainTops: mainControls.map(element => element.getBoundingClientRect().top) })
          // Wait for the actual transition, rather than assuming the browser
          // paints its first frame immediately on a busy software renderer.
          if (expansion.dataset.open !== wasOpen && expansion.getAnimations().length === 0 && frames.length > 1) {
            clearTimeout(timeout)
            resolve()
          } else requestAnimationFrame(frame)
        }
        requestAnimationFrame(frame)
      })
      return frames
    })
    const opening = await sample()
    const closing = await sample()
    const low = closing.at(-1)!.height
    const high = opening.at(-1)!.height
    expect(high).toBeGreaterThan(low)
    for (const frames of [opening, closing]) {
      expect(frames.some(frame => frame.height > low + 1 && frame.height < high - 1)).toBe(true)
      for (const frame of frames) {
        expect(frame.bottom).toBeCloseTo(opening[0].bottom, 0)
        for (const [index, top] of frame.mainTops.entries()) expect(top).toBeCloseTo(fixedTops[index], 0)
      }
    }
    // Dismiss during opening, then reopen during closing. Hidden content is
    // immediately inert; CSS reverses the current transition without timers.
    await trigger.evaluate(button => (button as HTMLButtonElement).click())
    await expect.poll(() => expansion.evaluate(el => el.getAnimations().length)).toBeGreaterThan(0)
    await page.keyboard.press('Escape')
    await expect(expansion).toHaveAttribute('inert', '')
    await expectNoCardFocus(card)
    await trigger.press('ArrowDown')
    await expect(page.getByRole('menuitemradio', { name: 'Ogee', exact: true })).toBeFocused()
    await page.keyboard.press('Escape')
    await expect.poll(() => expansion.evaluate(el => el.getBoundingClientRect().height)).toBe(0)
    await page.emulateMedia({ reducedMotion: 'reduce' })
    await expect.poll(() => expansion.evaluate(el => getComputedStyle(el).transitionDuration)).toBe('0s')
    await trigger.press('ArrowDown')
    await expect(expansion).toHaveAttribute('data-open', 'true')
    expect(await expansion.evaluate(el => el.getAnimations().length)).toBe(0)
    await page.keyboard.press('Escape')
    await expect(expansion).toHaveAttribute('data-open', 'false')
    expect(await expansion.evaluate(el => el.getBoundingClientRect().height)).toBe(0)
  })
})

test('More Shapes closes after each choice, and consecutive choices update the armed preview', async ({ page }) => {
  await setup(page)
  const id = await page.evaluate(() => window.__hew_test!.drawBox([0, 0, 0], [2, 2, 0], 1))
  await page.keyboard.press('Shift+F')
  await clickWorld(page, [1, 0.03, 1])
  await expect(page.getByTestId('measurement-box')).toBeVisible()
  await page.keyboard.type('20')
  const beforeHash = await hash(page), beforeDepth = await depth(page)
  // Observe successful real previews without changing their requests or results.
  // The Preview E2E server exposes the same module graph the app imports.
  await page.evaluate(async () => {
    const { Scene } = await import(/* @vite-ignore */ '/src/wasm/pkg/wasm_api.js')
    const { getFilletSettings } = await import(/* @vite-ignore */ '/src/tools/filletSettings.ts')
    const preview = Scene.prototype.blend_preview_typed
    const seen: Array<{ id: string; shape: string }> = []
    window.__filletPreviewProfiles = seen
    Scene.prototype.blend_preview_typed = function (this: InstanceType<typeof Scene>, object: bigint, spec: string) {
      const result = preview.call(this, object, spec)
      const request = JSON.parse(spec).profile
      const profile = getFilletSettings().profile
      if (profile.kind === 'shape' && request.kind === 'custom'
        && JSON.stringify(request.shape) === JSON.stringify(profile.shape)) {
        seen.push({ id: profile.id, shape: JSON.stringify(request.shape) })
      }
      return result
    }
  })
  const card = page.getByRole('region', { name: 'Fillet options' })
  const trigger = card.getByRole('button', { name: /^More shapes/ })
  const menu = card.getByRole('menu', { name: 'Additional edge profiles' })
  const settled = () => expect.poll(() => card.locator('.fillet-profile-expansion').evaluate(el => el.getAnimations().length)).toBe(0)
  const controls = [card.getByRole('group', { name: 'Quick edge shape' }), card.getByRole('textbox', { name: 'Facets' })]
  const positions = await Promise.all(controls.map(control => control.boundingBox()))
  const choices = [
    ['Ogee', 'builtin:ogee'], ['Roman ogee', 'builtin:roman-ogee'], ['Bead', 'builtin:bead'],
  ] as const
  let previousShape: string | undefined
  for (const [index, [name, profileId]] of choices.entries()) {
    await page.evaluate(() => { window.__filletPreviewProfiles!.length = 0 })
    const choice = menu.getByRole('menuitemradio', { name, exact: true })
    if (index < 2) {
      await trigger.press('ArrowDown')
      if (index === 1) await menu.getByRole('menuitemradio', { name: 'Ogee', exact: true }).press('ArrowRight')
      await expect(choice).toBeFocused()
      await choice.press('Enter')
      await expectNoCardFocus(card)
    } else {
      await trigger.click()
      await choice.click()
    }
    // The menu closes on the choice; the pick stays armed.
    await expect(trigger).toHaveAttribute('aria-expanded', 'false')
    await expect(menu).toHaveCount(0)
    await settled()
    await expect(trigger).toContainText(name)
    expect(await activeTool(page)).toContain('Fillet')
    await expect.poll(() => page.evaluate(() => window.__filletPreviewProfiles?.at(-1)?.id)).toBe(profileId)
    const shape = await page.evaluate(() => window.__filletPreviewProfiles!.at(-1)!.shape)
    expect(shape).not.toBe(previousShape)
    previousShape = shape
    for (const [index, control] of controls.entries()) {
      const bounds = (await control.boundingBox())!
      expect(bounds.x).toBeCloseTo(positions[index]!.x, 0)
      expect(bounds.y).toBeCloseTo(positions[index]!.y, 0)
    }
    expect(await features(page, id)).toHaveLength(0)
    expect(await hash(page)).toBe(beforeHash)
    expect(await depth(page)).toBe(beforeDepth)
  }
  await trigger.click()
  await expect(menu.getByRole('menuitemradio', { name: 'Bead', exact: true })).toHaveAttribute('aria-checked', 'true')
  await expect(menu.locator('[aria-checked="true"]')).toHaveCount(1)
})

test('More Shapes preserves the existing Save Profile workflow', async ({ page }, info) => {
  await setup(page)
  await page.keyboard.press('Shift+F')
  const card = page.getByRole('region', { name: 'Fillet options' })
  const trigger = card.getByRole('button', { name: /^More shapes/ })
  const menu = card.getByRole('menu', { name: 'Additional edge profiles' })
  await expect(card.getByRole('menuitem', { name: 'Save profile…' })).toHaveCount(0)
  await trigger.press('ArrowDown')
  await expect(menu.getByRole('menuitem', { name: 'Save profile…' })).toBeDisabled()
  const ogee = menu.getByRole('menuitemradio', { name: 'Ogee', exact: true })
  await ogee.press('Enter')
  await expect(menu).toHaveCount(0)
  await trigger.press('ArrowDown')
  await expect(ogee).toBeFocused()
  const save = menu.getByRole('menuitem', { name: 'Save profile…' })
  await ogee.press('End')
  await expect(save).toBeEnabled()
  await expect(save).toBeFocused()
  await expect.poll(() => card.locator('.fillet-profile-expansion').evaluate(el => el.getAnimations().length)).toBe(0)
  await shot(page, info, 'save-profile-enabled')
  await save.press('Enter')
  const dialog = page.getByRole('dialog', { name: 'Save profile', exact: true })
  await expect(dialog).toBeVisible()
  await expect(menu).toHaveCount(0)
  // Open and dismiss the existing prompt; do not write a Library file.
  await page.keyboard.press('Escape')
  await expect(dialog).toHaveCount(0)
  await expect(trigger).toContainText('Ogee')
  await expect(save).toHaveCount(0)
  // Preserve the existing dialog's focus lifecycle: closing it frees tool shortcuts.
  await page.keyboard.press('l')
  await expect(card).toHaveCount(0)
})

test('More Shapes falls back to one column with a reserved scrollbar and Tab reaches Shape help', async ({ page }, info) => {
  await page.setViewportSize({ width: 1280, height: 720 })
  await setup(page)
  await page.keyboard.press('Shift+F')
  const card = page.getByRole('region', { name: 'Fillet options' })
  const trigger = card.getByRole('button', { name: /^More shapes/ })
  await trigger.press('ArrowDown')
  const menu = card.getByRole('menu', { name: 'Additional edge profiles' })
  await expect(menu.getByRole('menuitemradio')).toHaveCount(7)
  // Represent a platform that reserves scrollbar width instead of overlaying
  // it. A border, not `scrollbar-gutter`: overlay scrollbars reserve no gutter.
  // Like a scrollbar, and unlike padding, a border is outside `clientWidth`.
  await menu.evaluate(el => { (el as HTMLElement).style.borderRight = '15px solid transparent' })
  await expect.poll(() => card.locator('.fillet-profile-expansion').evaluate(el => el.getAnimations().length)).toBe(0)
  expect(await menu.locator('.fillet-profile-choices').first().evaluate(el => getComputedStyle(el).gridTemplateColumns.split(' ').length)).toBe(1)
  expect(await menu.evaluate(el => el.scrollWidth <= el.clientWidth)).toBe(true)
  await shot(page, info, 'menu-one-column')
  await page.keyboard.press('End')
  await expect(menu.getByRole('menuitemradio', { name: 'Cavetto', exact: true })).toBeFocused()
  await page.keyboard.press('Tab')
  await expect(menu).toHaveCount(0)
  await expect(card.getByRole('button', { name: 'About Shape' })).toBeFocused()
})

test.describe('Fillet shape selector consistency', () => {
  for (const theme of ['light', 'dark'] as const) {
    test(`mockup hierarchy, combined profile menu and corner modes in ${theme}`, async ({ page }, info) => {
      await page.setViewportSize({ width: 1280, height: 900 })
      await page.addInitScript(theme => localStorage.setItem('hew.settings.theme', theme), theme)
      await setup(page)
      const id = await page.evaluate(() => window.__hew_test!.drawBox([0, 0, 0], [2, 2, 0], 1))
      await page.evaluate(id => window.__hew_test!.selectObjects([id]), id)
      await expect(page.getByText('1 object')).toBeVisible()
      await page.keyboard.press('Shift+F')
      const card = page.getByRole('region', { name: 'Fillet options' })
      const more = card.getByRole('button', { name: /^More shapes/ })
      const menu = card.getByRole('menu', { name: 'Additional edge profiles' })
      const primary = card.getByRole('group', { name: 'Quick edge shape' })
      const corners = card.getByRole('radiogroup', { name: 'Corners' })
      await expect(corners).toBeVisible()
      for (const expanded of [false, true]) {
        if (expanded) await more.press('ArrowDown')
        await expect.poll(() => card.locator('.fillet-profile-expansion').evaluate(el => el.getAnimations().length)).toBe(0)
        const box = async (locator: typeof more) => (await locator.boundingBox())!
        const h = await box(card.getByRole('button', { name: 'About Fillet' }))
        const t = await box(more), sh = await box(card.getByText('Shape', { exact: true })), p = await box(primary)
        const f = await box(card.getByRole('textbox', { name: 'Facets' })), c = await box(corners)
        const saved = card.getByRole('group', { name: 'My profiles' })
        const save = menu.getByRole('menuitem', { name: 'Save profile…' })
        expect(h.y + h.height).toBeLessThanOrEqual(t.y)
        if (expanded) {
          const m = await box(menu)
          expect(t.y + t.height).toBeLessThanOrEqual(m.y)
          expect(m.y - t.y - t.height).toBeLessThanOrEqual(7)
          expect(m.y + m.height).toBeLessThanOrEqual(sh.y)
          await expect(menu.getByRole('menuitemradio')).toHaveCount(7)
          await expect(menu.getByRole('menuitemradio', { name: 'Roman ogee', exact: true })).toHaveCount(1)
          expect(await menu.locator('[data-profile-section=library]').count()).toBe(1)
          const builtin = await box(menu.getByRole('group', { name: 'Built-in' })), my = await box(saved)
          expect(builtin.y + builtin.height).toBeLessThanOrEqual(my.y)
          await expect(saved).toHaveCount(1)
          await expect(saved.getByText('No saved profiles yet.')).toBeVisible()
          const actions = menu.locator('[data-profile-section=actions]')
          await expect(actions).toHaveCount(1)
          expect(await saved.evaluate(el => el.nextElementSibling?.getAttribute('data-profile-section'))).toBe('actions')
          const action = await box(save)
          expect(my.y + my.height).toBeLessThanOrEqual(action.y)
          await expect(save).toHaveCount(1)
          await expect(save).toBeVisible()
        } else {
          await expect(menu).toHaveCount(0)
          expect(t.y + t.height).toBeLessThanOrEqual(sh.y)
          await expect(saved).toHaveCount(0)
          await expect(card.getByText('No saved profiles yet.')).toBeHidden()
          await expect(save).toHaveCount(0)
        }
        expect(sh.y + sh.height).toBeLessThanOrEqual(p.y)
        expect(p.y + p.height).toBeLessThanOrEqual(f.y)
        expect(f.y + f.height).toBeLessThanOrEqual(c.y)
        for (const name of ['Round', 'Chamfer', 'Cove', 'Bullnose']) {
          const button = primary.getByRole('button', { name, exact: true })
          await expect(button.locator('svg')).toBeVisible()
          expect(await button.evaluate(el => el.scrollWidth <= el.clientWidth)).toBe(true)
        }
        const state = expanded ? 'expanded' : 'closed'
        await shot(page, info, `${theme}-${state}`)
        await card.screenshot({ path: info.outputPath(`${theme}-card-${state}.png`) })
      }
      await page.keyboard.press('Escape')
      const chamfer = primary.getByRole('button', { name: 'Chamfer', exact: true })
      await chamfer.focus(); await page.keyboard.press('Enter')
      // A keyboard pick hands the keyboard back to the tool.
      await expectNoCardFocus(card)
      await expect(chamfer).toHaveAttribute('aria-pressed', 'true')
      await expect(card.getByRole('textbox', { name: 'Facets' })).toHaveCount(0)
      await expect(corners.getByRole('radio', { name: 'Flat', exact: true })).toBeVisible()
      await more.press('ArrowDown')
      await expect(corners.getByRole('radio', { name: 'Mitered', exact: true })).toBeVisible()
      await page.keyboard.press('Escape')
      await expectNoCardFocus(card)
      // Native primary-button clicks still only change preview settings.
      await more.press('ArrowDown')
      await primary.getByRole('button', { name: 'Round', exact: true }).click()
      await expect(menu).toHaveCount(0)
      await expect(primary.getByRole('button', { name: 'Round', exact: true })).toHaveAttribute('aria-pressed', 'true')
      expect(await features(page, id)).toHaveLength(0)
    })
  }
})

test('Fillet main settings and combined profile menu keep their order when optional rows are hidden', async ({ page }, info) => {
  await page.setViewportSize({ width: 1280, height: 720 })
  await setup(page)
  await page.keyboard.press('Shift+F')
  const card = page.getByRole('region', { name: 'Fillet options' })
  const more = card.getByRole('button', { name: /^More shapes/ })
  const facets = card.getByRole('textbox', { name: 'Facets' })
  const menu = card.getByRole('menu', { name: 'Additional edge profiles' })
  await expect(facets).toBeVisible()
  await expect(card.getByRole('radiogroup', { name: 'Corners' })).toHaveCount(0)
  await more.press('ArrowDown')
  await expect(menu.getByRole('menuitemradio')).toHaveCount(7)
  await expect.poll(() => card.locator('.fillet-profile-expansion').evaluate(el => el.getAnimations().length)).toBe(0)
  const fb = (await facets.boundingBox())!, mb = (await menu.boundingBox())!, tb = (await more.boundingBox())!
  expect(tb.y + tb.height).toBeLessThanOrEqual(mb.y)
  expect(mb.y + mb.height).toBeLessThanOrEqual((await card.getByRole('group', { name: 'Quick edge shape' }).boundingBox())!.y)
  const save = menu.getByRole('menuitem', { name: 'Save profile…' })
  const saveBounds = (await save.boundingBox())!
  expect(saveBounds.y + saveBounds.height).toBeLessThanOrEqual((await card.getByRole('group', { name: 'Quick edge shape' }).boundingBox())!.y)
  expect((await card.getByRole('group', { name: 'Quick edge shape' }).boundingBox())!.y).toBeLessThan(fb.y)
  await page.keyboard.press('Escape')
  await card.getByRole('button', { name: 'Chamfer', exact: true }).focus()
  await page.keyboard.press('Enter')
  await expect(facets).toHaveCount(0)
  await expect(card.getByRole('radiogroup', { name: 'Corners' })).toHaveCount(0)
  await shot(page, info, 'optional-settings-hidden-closed')
  await more.press('ArrowDown')
  await expect.poll(() => card.locator('.fillet-profile-expansion').evaluate(el => el.getAnimations().length)).toBe(0)
  await expect(menu).toBeVisible()
  await expect(facets).toHaveCount(0)
  await expect(card.getByRole('radiogroup', { name: 'Corners' })).toHaveCount(0)
  await shot(page, info, 'optional-settings-hidden-expanded')
  await page.keyboard.press('Escape')
  await expectNoCardFocus(card)
})

// ---------------------------------------------------------------------------
// Push/Pull on rounds and chamfers inside a component, and on world objects.
// The harness builds the box, makes it a component with a second instance, and
// rounds or chamfers one edge (it stands in for hovering that edge); every
// edit after that is a real pointer or keyboard event: a double-click to open
// the component, the Push/Pull tool's click on a facet, typed distance, Enter.
// A positive typed distance pulls the facet away from the solid (shrinks the
// blend); a negative one pushes into it (grows the blend). The distance is the
// facet's own move along its normal, so a change in the blend's size is that
// distance over the blend's depth ratio: a round's facet is a fraction
// (sqrt(2) - 1) of the radius from the corner, a symmetric chamfer's face
// 1 / sqrt(2) of its setback. The specs type the distance that makes the size
// change the playtest names.
// ---------------------------------------------------------------------------

const ROUND_5MM = '{"kind":"round","radius":0.005,"segments":6}'
const CHAMFER_5MM = '{"kind":"chamfer","setback_a":0.005,"setback_b":0.005}'

/** A camera close on the top front edge of a box whose front face is at y = 0
 *  and top at z = `top`, centered on x = `cx`: a 5 mm blend spans tens of pixels. */
async function lookAtTopFrontEdge(page: Page, cx: number, top: number): Promise<void> {
  await page.evaluate(
    (c) =>
      window.__hew_test!.setCamera({
        position: [c.cx + 0.03, -0.2, c.top + 0.12],
        target: [c.cx, 0, c.top - 0.005],
        up: [0, 0, 1],
        fovDeg: 14,
      }),
    { cx, top },
  )
  await settleFrame(page)
}

/** A point on the blend's strip that is not on a face: for a round, the middle of
 *  the facet 37.5 degrees round the arc; for a chamfer, the middle of its one
 *  face. `size` is the blend's size in meters; the box's top is at `top`. */
function blendFacetPoint(
  kind: 'round' | 'chamfer',
  cx: number,
  top: number,
  size: number,
): [number, number, number] {
  if (kind === 'chamfer') return [cx, size / 2, top - size / 2]
  const a = (37.5 * Math.PI) / 180
  const rr = size * Math.cos((7.5 * Math.PI) / 180)
  return [cx, size - rr * Math.cos(a), top - size + rr * Math.sin(a)]
}

interface PartSetup {
  component: string
  /** The instance at x = 0..0.1 and the one beside it at x = 0.25..0.35. */
  first: string
  second: string
  member: string
}

/** A 100 mm box made a component, a second instance beside it, and the top
 *  front edge blended at 5 mm in the first. */
async function setupBlendedPart(page: Page, profile: string): Promise<PartSetup> {
  await setup(page)
  return page.evaluate((profile) => {
    const t = window.__hew_test!
    const box = t.drawBox([0, 0, 0], [0.1, 0.1, 0], 0.1)
    const made = t.makeComponent([box])
    const second = t.placeInstance(made.component, 0.25, 0, 0)
    const member = t.getComponentMemberObjects(made.component)[0]
    t.filletEdgesInInstance(made.instance, member, [[0.05, 0, 0.1]], profile)
    return { component: made.component, first: made.instance, second, member }
  }, profile)
}

/** The component's one blend, as the Fillet tool reports its size, in mm. */
async function blendSizeMm(page: Page, member: string): Promise<number | null> {
  const rows = await features(page, member)
  return rows.length === 0 ? null : rows[0].size! * 1000
}

/** Double-click the first instance's top face to open the component. */
async function openComponent(page: Page, cx: number, top: number): Promise<void> {
  await page.evaluate(
    (c) =>
      window.__hew_test!.setCamera({
        position: [c.cx + 0.2, -0.3, c.top + 0.25],
        target: [c.cx, 0.05, c.top / 2],
        up: [0, 0, 1],
        fovDeg: 30,
      }),
    { cx, top },
  )
  await settleFrame(page)
  await page.keyboard.press('Space')
  const p = await pagePoint(page, [cx, 0.05, top])
  await page.mouse.dblclick(p.x, p.y)
  await expect(outlinerEditingChips(page)).toHaveCount(1)
  await page.waitForTimeout(200)
}

/** Push/Pull on the blend facet at `at`: arm the tool, press and release on
 *  it, type `mm` and Enter. */
async function pushPullFacetByTyping(page: Page, at: [number, number, number], mm: string): Promise<void> {
  await page.keyboard.press('p')
  await clickWorld(page, at)
  await page.keyboard.type(mm)
  await page.keyboard.press('Enter')
  await page.waitForTimeout(250)
}

/** The facet's own move, in mm, that changes a blend's size by `sizeMm`. */
const roundMoveMm = (sizeMm: number): string => (sizeMm * (SQRT2 - 1)).toFixed(6)
const chamferMoveMm = (sizeMm: number): string => (sizeMm / SQRT2).toFixed(6)

/** Every toast on screen: Push/Pull's refusals and notes land there. */
const toasts = (page: Page) => page.getByTestId('toast')

/** The blend sizes, in mm, that `instance` draws. The instance the component
 *  was opened through draws from the session, so ask about the other one. */
async function sizesSeenBy(page: Page, instance: string): Promise<Array<number | null>> {
  return page.evaluate((i) => {
    const t = window.__hew_test!
    return t.getInstanceExpandedMembers(i).flatMap((o) => t.blendFeatures(o).map((r) => (r.size === null ? null : r.size * 1000)))
  }, instance)
}

/** How many expanded members `instance` draws. Guards the empty-list
 *  assertions: `sizesSeenBy(...)` is `[]` both when the blend is gone and
 *  when the member list was never expanded. */
async function expandedMemberCount(page: Page, instance: string): Promise<number> {
  return page.evaluate((i) => window.__hew_test!.getInstanceExpandedMembers(i).length, instance)
}

/** The volume of a plain 100 mm cube, built beside whatever is there, for
 *  "the box matches an unchamfered one". */
async function plainCubeVolume(page: Page): Promise<number> {
  return page.evaluate(() => {
    const t = window.__hew_test!
    const id = t.drawBox([0.5, 0.5, 0], [0.6, 0.6, 0], 0.1)
    return t.getObjectVolume(id)
  })
}

test('Push/Pull in an open component: grow a round facet by 2 mm, and the second instance shows it', async ({ page }, info) => {
  test.setTimeout(120_000)
  const part = await setupBlendedPart(page, ROUND_5MM)
  expect(await blendSizeMm(page, part.member)).toBeCloseTo(5, 4)
  await openComponent(page, 0.05, 0.1)
  await lookAtTopFrontEdge(page, 0.05, 0.1)
  await shot(page, info, 'pp-round-before')
  await pushPullFacetByTyping(page, blendFacetPoint('round', 0.05, 0.1, 0.005), `-${roundMoveMm(2)}`)
  await expect(toasts(page)).toHaveCount(0)
  expect(await blendSizeMm(page, part.member)).toBeCloseTo(7, 3)
  expect(await sizesSeenBy(page, part.second)).toEqual([expect.closeTo(7, 3)])
  await shot(page, info, 'pp-round-grown')
})

test('Push/Pull in an open component: shrink a round facet past the round, and it is gone from both instances', async ({ page }, info) => {
  test.setTimeout(120_000)
  const part = await setupBlendedPart(page, ROUND_5MM)
  await openComponent(page, 0.05, 0.1)
  await lookAtTopFrontEdge(page, 0.05, 0.1)
  const plain = await plainCubeVolume(page)
  await pushPullFacetByTyping(page, blendFacetPoint('round', 0.05, 0.1, 0.005), '6')
  await expect(toasts(page)).toHaveCount(0)
  expect(await features(page, part.member)).toHaveLength(0)
  expect(await expandedMemberCount(page, part.second)).toBeGreaterThan(0)
  expect(await sizesSeenBy(page, part.second)).toEqual([])
  // The corner is square again: the cube is whole.
  expect(await page.evaluate((m) => window.__hew_test!.getObjectVolume(m), part.member)).toBeCloseTo(plain, 8)
  await shot(page, info, 'pp-round-gone')
  // The Fillet tool offers a fresh fillet on that edge: hover says so, a
  // click arms it with the radius readout.
  await page.keyboard.press('Escape')
  await page.keyboard.press('Shift+F')
  await moveToWorld(page, [0.05, 0.0005, 0.1])
  await page.waitForTimeout(150)
  await expect(page.getByText('Click an edge or a face to round it', { exact: false })).toBeVisible()
  await clickWorld(page, [0.05, 0.0005, 0.1])
  await page.waitForTimeout(150)
  await expect(page.getByTestId('measurement-box').getByText('Radius', { exact: true })).toBeVisible()
})

test('Push/Pull in an open component: a 5 mm chamfer shrinks to 3 mm, then goes, and the box is whole', async ({ page }, info) => {
  test.setTimeout(120_000)
  const part = await setupBlendedPart(page, CHAMFER_5MM)
  expect(await blendSizeMm(page, part.member)).toBeCloseTo(5, 4)
  await openComponent(page, 0.05, 0.1)
  await lookAtTopFrontEdge(page, 0.05, 0.1)
  const plain = await plainCubeVolume(page)
  await pushPullFacetByTyping(page, blendFacetPoint('chamfer', 0.05, 0.1, 0.005), chamferMoveMm(2))
  await expect(toasts(page)).toHaveCount(0)
  expect(await blendSizeMm(page, part.member)).toBeCloseTo(3, 3)
  expect(await sizesSeenBy(page, part.second)).toEqual([expect.closeTo(3, 3)])
  await shot(page, info, 'pp-chamfer-3mm')
  await pushPullFacetByTyping(page, blendFacetPoint('chamfer', 0.05, 0.1, 0.003), '6')
  await expect(toasts(page)).toHaveCount(0)
  expect(await features(page, part.member)).toHaveLength(0)
  expect(await expandedMemberCount(page, part.second)).toBeGreaterThan(0)
  expect(await sizesSeenBy(page, part.second)).toEqual([])
  expect(await page.evaluate((m) => window.__hew_test!.getObjectVolume(m), part.member)).toBeCloseTo(plain, 8)
  await shot(page, info, 'pp-chamfer-gone')
})

test('Push/Pull in an open component: the top face up 10 mm keeps a 5 mm round that the Fillet tool still edits', async ({ page }, info) => {
  test.setTimeout(120_000)
  const part = await setupBlendedPart(page, ROUND_5MM)
  await openComponent(page, 0.05, 0.1)
  await lookAtTopFrontEdge(page, 0.05, 0.1)
  await page.keyboard.press('p')
  await clickWorld(page, [0.05, 0.02, 0.1])
  await page.keyboard.type('10')
  await page.keyboard.press('Enter')
  await page.waitForTimeout(250)
  await expect(toasts(page)).toHaveCount(0)
  const b = await page.evaluate((m) => window.__hew_test!.getObjectBounds(m), part.member)
  expect(b[5]).toBeCloseTo(0.11, 6)
  expect(b[5] - b[2]).toBeCloseTo(0.11, 6)
  expect(await blendSizeMm(page, part.member)).toBeCloseTo(5, 3)
  expect((await features(page, part.member))[0].intact).toBe(true)
  await shot(page, info, 'pp-top-raised')
  // The round is a round still: the Fillet tool takes it from its hover, and a
  // typed size resizes it.
  await lookAtTopFrontEdge(page, 0.05, 0.11)
  await page.keyboard.press('Shift+F')
  await moveToWorld(page, blendFacetPoint('round', 0.05, 0.11, 0.005))
  await page.waitForTimeout(150)
  await expect(page.getByText('Click to resize this fillet', { exact: false })).toBeVisible()
  await page.mouse.down()
  await page.mouse.up()
  await page.waitForTimeout(150)
  await expect(page.getByText('Drag the handle or type a size', { exact: false })).toBeVisible()
  await page.keyboard.type('6')
  await page.keyboard.press('Enter')
  await page.waitForTimeout(250)
  expect(await blendSizeMm(page, part.member)).toBeCloseTo(6, 3)
})

for (const [label, side] of [['25.4 mm', 0.0254], ['1 m', 1]] as const) {
  test(`Push/Pull on a world ${label} box: a 5 mm chamfer pulled 4.9995 mm is gone, the corner square, no message`, async ({ page }, info) => {
    test.setTimeout(120_000)
    await setup(page)
    const ids = await page.evaluate(
      (side) => {
        const t = window.__hew_test!
        const id = t.drawBox([0, 0, 0], [side, side, 0], side)
        const plain = t.drawBox([side * 3, 0, 0], [side * 4, side, 0], side)
        t.filletEdges(id, [[side / 2, 0, side]], '{"kind":"chamfer","setback_a":0.005,"setback_b":0.005}')
        return { id, plain }
      },
      side,
    )
    expect(await blendSizeMm(page, ids.id)).toBeCloseTo(5, 4)
    await lookAtTopFrontEdge(page, side / 2, side)
    await pushPullFacetByTyping(page, blendFacetPoint('chamfer', side / 2, side, 0.005), chamferMoveMm(4.9995))
    await expect(toasts(page)).toHaveCount(0)
    expect(await features(page, ids.id)).toHaveLength(0)
    const [v, plainV] = await page.evaluate(
      (ids) => [window.__hew_test!.getObjectVolume(ids.id), window.__hew_test!.getObjectVolume(ids.plain)],
      ids,
    )
    expect(v).toBeCloseTo(plainV, 9)
    await shot(page, info, `pp-world-${side}`)
  })
}
