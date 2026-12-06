import { test, expect, type Page, type TestInfo } from '@playwright/test'
import { settleFrame } from './helpers/render'
import { MULTI_CLICK_MS } from '../src/viewport/multiClick'
import { requiresPreview } from './helpers/preview'

// Drives a Preview feature: skipped in the production-shape run (e2e/helpers/preview.ts).
requiresPreview('fillet')

declare global {
  interface Window {
    __hew_test?: import('../src/test/harness').HewTestHarness
  }
}

/**
 * Rounding an edge beside an earlier round, by real pointer and keyboard
 * events: a 100 x 60 x 40 mm box drawn with the Rectangle and Push/Pull
 * tools. The tangent chain from the neighbor of a rounded edge runs round
 * that round's flat end and down the upright edge; the size decides whether
 * the whole chain is taken or the neighbor alone. The harness only places
 * guide points to click on, sets the camera, and reads back the model.
 *
 * Whether the chain is highlighted is read off the screen: the selection
 * color near the middle of the upright edge, and near the neighbor.
 *
 * Set HEW_E2E_SHOTS to a directory to keep the screenshots there.
 */

type V3 = [number, number, number]

/** Millimeters to the meters the harness speaks. */
const m = (x: number, y: number, z: number): V3 => [x / 1000, y / 1000, z / 1000]

/** On the top face just inside the edge at x = 0, which runs along y. */
const NEIGHBOR = m(0.3, 30, 40)
const ON_NEIGHBOR = m(0, 45, 40)
const ON_UPRIGHT = m(0, 0, 20)

/** The radius handle once the neighbor is armed by a click at `NEIGHBOR`:
 *  off the edge along the bisector of the top and the side face. */
const handle = (size: number): V3 => m(-size / Math.SQRT2, 30, 40 + size / Math.SQRT2)

async function look(page: Page, position: V3, target: V3, fovDeg: number): Promise<void> {
  await page.evaluate((pose) => window.__hew_test!.setCamera(pose), { position, target, up: [0, 0, 1] as V3, fovDeg })
  // `setCamera` leaves the matrices stale until the next frame, and
  // `worldToScreen` projects through them.
  await settleFrame(page)
}

/** The corner and the whole of the upright and a good part of the neighbor. */
const overview = (page: Page): Promise<void> => look(page, m(-130, -90, 120), m(0, 20, 28), 40)
/** Close on the corner where the earlier round ends. */
const closeUp = (page: Page): Promise<void> => look(page, m(-16, -9, 49), m(0, 1, 39.3), 26)

async function pagePoint(page: Page, w: V3): Promise<{ x: number; y: number }> {
  const box = await page.locator('canvas').first().boundingBox()
  if (box === null) throw new Error('no canvas')
  const p = await page.evaluate((w) => window.__hew_test!.worldToScreen(w), w)
  if (p.behind) throw new Error(`world point ${w.join(',')} is behind the camera`)
  return { x: box.x + p.x, y: box.y + p.y }
}

async function moveToWorld(page: Page, w: V3): Promise<void> {
  const p = await pagePoint(page, w)
  await page.mouse.move(p.x, p.y, { steps: 3 })
  await page.waitForTimeout(150)
}

async function clickWorld(page: Page, w: V3): Promise<void> {
  // Clear of the double-click window, so each click is a click of its own.
  await page.waitForTimeout(MULTI_CLICK_MS + 100)
  await moveToWorld(page, w)
  await page.mouse.down()
  await page.mouse.up()
  await page.waitForTimeout(200)
}

async function typeEnter(page: Page, text: string): Promise<void> {
  await page.keyboard.type(text)
  await page.keyboard.press('Enter')
  await page.waitForTimeout(400)
}

async function shot(page: Page, info: TestInfo, name: string): Promise<void> {
  await settleFrame(page)
  const dir = process.env.HEW_E2E_SHOTS
  await page.screenshot({ path: dir ? `${dir}/${name}.png` : info.outputPath(`${name}.png`) })
}

/** How many pixels of the selection color lie on the model's point `w`,
 *  seen close up from `eye`: within a quarter of a millimeter of it, so that
 *  a preview's rails, which run half a millimeter or more to either side of
 *  an edge, are not counted. */
async function highlighted(page: Page, eye: V3, w: V3): Promise<number> {
  await look(page, eye, w, 40)
  const p = await pagePoint(page, w)
  const png = await page.screenshot({ clip: { x: p.x - 8, y: p.y - 8, width: 16, height: 16 } })
  return page.evaluate(async (data) => {
    const image = new Image()
    image.src = `data:image/png;base64,${data}`
    await image.decode()
    const canvas = document.createElement('canvas')
    canvas.width = image.width
    canvas.height = image.height
    const context = canvas.getContext('2d')!
    context.drawImage(image, 0, 0)
    const d = context.getImageData(0, 0, canvas.width, canvas.height).data
    let n = 0
    for (let i = 0; i < d.length; i += 4) if (d[i] > 225 && d[i + 1] > 130 && d[i + 1] < 200 && d[i + 2] < 70) n++
    return n
  }, png.toString('base64'))
}

/** The highlight covers the neighbor, and the upright too (`whole`) or not.
 *  Leaves the overview camera. */
async function expectHighlight(page: Page, whole: boolean, what: string): Promise<void> {
  await expect
    .poll(() => highlighted(page, m(-18, 45, 58), ON_NEIGHBOR), { message: `${what}: the neighbor` })
    .toBeGreaterThan(10)
  const upright = expect.poll(() => highlighted(page, m(-18, -18, 22), ON_UPRIGHT), { message: `${what}: the upright` })
  if (whole) await upright.toBeGreaterThan(10)
  else await upright.toBe(0)
  await overview(page)
}

/** Blends as `kind size-in-mm intact`, smallest first. */
async function blends(page: Page, id: string): Promise<string[]> {
  const rows = await page.evaluate((id) => window.__hew_test!.blendFeatures(id), id)
  return rows
    .map((r) => `${r.kind} ${r.size === null ? 'none' : +(r.size * 1000).toFixed(3)} ${r.intact ? 'intact' : 'broken'}`)
    .sort()
}

const solid = (page: Page, id: string) => page.evaluate((id) => window.__hew_test!.isObjectSolid(id), id)

/** Presses the radius handle where `from` mm leaves it, drags it to `to` mm,
 *  keeps a screenshot of the held drag, and lets go: the pick stays armed at
 *  that size. */
async function drag(page: Page, info: TestInfo, from: number, to: number, name: string): Promise<void> {
  await moveToWorld(page, handle(from))
  await page.mouse.down()
  await moveToWorld(page, handle(to))
  await shot(page, info, name)
  await page.mouse.up()
  await page.waitForTimeout(200)
}

/** A fresh document in millimeters holding the box. */
async function drawBox(page: Page): Promise<string> {
  await page.goto('/')
  await page.waitForFunction(() => window.__hew_test?.isReady() === true, null, { timeout: 60_000 })
  await page.evaluate(() => window.__hew_test!.setLengthUnit('mm'))
  await page.evaluate(
    ([a, b]) => {
      window.__hew_test!.addGuidePoint(...a)
      window.__hew_test!.addGuidePoint(...b)
    },
    [m(0, 0, 0), m(100, 60, 0)] as const,
  )
  await look(page, m(50, -60, 250), m(50, 30, 0), 45)
  await page.keyboard.press('r')
  await clickWorld(page, m(0, 0, 0))
  await clickWorld(page, m(100, 60, 0))
  await page.evaluate(() => window.__hew_test!.deleteAllGuides())
  await settleFrame(page)
  await page.keyboard.press('p')
  await clickWorld(page, m(50, 30, 0))
  // Head upward so the typed distance goes out of the face.
  await moveToWorld(page, m(50, 30, 12))
  await typeEnter(page, '40')
  await page.keyboard.press(' ')
  const ids = await page.evaluate(() => window.__hew_test!.getObjectIds())
  expect(ids).toHaveLength(1)
  expect((await page.evaluate((id) => window.__hew_test!.getObjectVolume(id), ids[0])) * 1e9).toBeCloseTo(240_000, 1)
  return ids[0]
}

/** With the Fillet tool active: click the top front edge, type, Enter. */
async function roundFront(page: Page, size: string): Promise<void> {
  await look(page, m(50, -110, 130), m(50, 10, 35), 40)
  await clickWorld(page, m(50, 0.4, 40))
  await typeEnter(page, size)
}

test('Fillet: beside a 0.5 mm round, a typed 1 mm takes the neighbor alone and builds', async ({ page }, info) => {
  test.setTimeout(150_000)
  const id = await drawBox(page)
  await page.keyboard.press('Shift+F')
  await roundFront(page, '0.5')
  expect(await blends(page, id)).toEqual(['fillet 0.5 intact'])

  await overview(page)
  await moveToWorld(page, NEIGHBOR)
  await expectHighlight(page, true, 'hover, before there is a size')
  await shot(page, info, 'beside-05-hover')

  await clickWorld(page, NEIGHBOR)
  await page.keyboard.type('1')
  await expectHighlight(page, false, 'armed with 1 mm typed')
  await shot(page, info, 'beside-05-typed-1')
  await page.keyboard.press('Enter')
  await page.waitForTimeout(400)
  expect(await blends(page, id)).toEqual(['fillet 0.5 intact', 'fillet 1 intact'])
  expect(await solid(page, id)).toBe(true)
  await page.keyboard.press(' ')
  await closeUp(page)
  await shot(page, info, 'beside-05-then-1-built')
})

test('Fillet: a drag across the whole chain’s limit changes the highlight', async ({ page }, info) => {
  test.setTimeout(150_000)
  const id = await drawBox(page)
  await page.keyboard.press('Shift+F')
  await roundFront(page, '0.5')

  await overview(page)
  // Arms at the last size, 0.5 mm, which the whole chain takes.
  await clickWorld(page, NEIGHBOR)
  await expectHighlight(page, true, 'armed at 0.5 mm')
  await shot(page, info, 'beside-05-armed')
  await drag(page, info, 0.5, 6, 'beside-05-drag-6')
  await expectHighlight(page, false, 'dragged to 6 mm')
  await drag(page, info, 6, 0.2, 'beside-05-drag-02')
  await expectHighlight(page, true, 'dragged back to 0.2 mm')
  // Far past anything the shape takes: the drag stops at the neighbor's own
  // largest size.
  await drag(page, info, 0.2, 70, 'beside-05-drag-limit')
  await expect(page.getByText(/Radius limited to (39\.9|40)\S* mm/)).toBeVisible()
  await expectHighlight(page, false, 'dragged past the largest size')
  await page.keyboard.press('Enter')
  await page.waitForTimeout(600)
  const got = await blends(page, id)
  expect(got).toHaveLength(2)
  expect(got.some((b) => /^fillet (39\.9\d*|40) intact$/.test(b)), got.join(', ')).toBe(true)
  expect(await solid(page, id)).toBe(true)
})

test('Fillet: beside a 1 mm round, a typed 1 mm takes the whole chain', async ({ page }, info) => {
  test.setTimeout(150_000)
  const id = await drawBox(page)
  await page.keyboard.press('Shift+F')
  await roundFront(page, '1')
  expect(await blends(page, id)).toEqual(['fillet 1 intact'])

  await overview(page)
  await clickWorld(page, NEIGHBOR)
  await page.keyboard.type('1')
  await expectHighlight(page, true, 'armed with 1 mm typed')
  await shot(page, info, 'beside-1-typed-1')
  await closeUp(page)
  // The typed preview is redrawn for the new view by the next key.
  await page.keyboard.press('Backspace')
  await page.keyboard.type('1')
  await shot(page, info, 'beside-1-typed-1-close')
  await page.keyboard.press('Enter')
  await page.waitForTimeout(600)
  expect(await solid(page, id)).toBe(true)
  const got = await blends(page, id)
  expect(got.length, got.join(', ')).toBeGreaterThan(0)
  expect(got.every((b) => b === 'fillet 1 intact'), got.join(', ')).toBe(true)
  await page.keyboard.press(' ')
  await shot(page, info, 'beside-1-then-1-built')
})
