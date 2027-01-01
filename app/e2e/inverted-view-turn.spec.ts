import { test, expect, type Locator, type Page } from '@playwright/test'

declare global {
  interface Window {
    __hew_test?: import('../src/test/harness').HewTestHarness
    __samples?: { up: V3; eye: V3; target: V3 }[]
  }
}

/**
 * View changes from an inverted view: a die click eases the roll back to
 * upright, and a view change that interrupts another starts from the camera
 * as it is. Real mouse events on the die; the camera is sampled every frame.
 */

type V3 = [number, number, number]

/** Turns are slowed by this factor so a frame is a small step of the turn. */
const SLOW = 10

async function setup(page: Page): Promise<void> {
  await page.goto('/')
  await page.waitForFunction(() => window.__hew_test?.isReady() === true, null, { timeout: 20_000 })
  await page.evaluate(() => {
    window.__hew_test!.drawBox([0, 0, 0], [1, 1, 1], 1)
  })
}

/** Pose the camera upside down, looking from `eye`, and wait for the die. */
async function invertedFrom(page: Page, eye: V3): Promise<void> {
  await page.evaluate(
    (position) => window.__hew_test!.setCamera({ position, target: [0, 0, 0], up: [0, 0, -1], fovDeg: 45 }),
    eye,
  )
  await settleDie(page)
}

async function settleDie(page: Page): Promise<void> {
  const drawing = (): Promise<string> => page.getByTestId('view-die-svg').evaluate((el) => el.innerHTML)
  await expect
    .poll(async () => {
      const before = await drawing()
      await page.waitForTimeout(150)
      return before === (await drawing())
    }, { timeout: 5000 })
    .toBe(true)
}

const face = (page: Page, id: string): Locator => page.locator(`[data-testid="view-die-svg"] [data-face="${id}"]`)

async function click(page: Page, l: Locator): Promise<void> {
  const b = (await l.boundingBox())!
  await page.mouse.move(b.x + b.width / 2, b.y + b.height / 2, { steps: 3 })
  await page.mouse.down()
  await page.mouse.up()
}

/** Slow the tween clock and start recording the camera every frame. */
async function record(page: Page): Promise<void> {
  await page.evaluate((slow) => {
    const real = performance.now.bind(performance)
    const t0 = real()
    performance.now = () => t0 + (real() - t0) / slow
    window.__samples = []
    const step = (): void => {
      const s = window.__hew_test!.getCameraState()
      window.__samples!.push({ up: s.up, eye: s.eye, target: s.target })
      requestAnimationFrame(step)
    }
    step()
  }, SLOW)
}

const sub = (a: V3, b: V3): V3 => [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
const dot = (a: V3, b: V3): number => a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
const unit = (a: V3): V3 => {
  const l = Math.hypot(...a)
  return [a[0] / l, a[1] / l, a[2] / l]
}

/** The screen's up in world space: `up` squared to the view direction. */
function screenUp(s: { up: V3; eye: V3; target: V3 }): V3 {
  const back = unit(sub(s.eye, s.target))
  const k = dot(s.up, back)
  return unit(sub(s.up, [back[0] * k, back[1] * k, back[2] * k]))
}

async function screenUps(page: Page): Promise<V3[]> {
  return (await page.evaluate(() => window.__samples!)).map(screenUp)
}

/** The largest turn of the screen's up between two frames, in degrees. */
function largestStep(ups: V3[]): number {
  let worst = 0
  for (let i = 1; i < ups.length; i++) {
    worst = Math.max(worst, (Math.acos(Math.min(1, Math.max(-1, dot(ups[i - 1]!, ups[i]!)))) * 180) / Math.PI)
  }
  return worst
}

async function lookingFrom(page: Page): Promise<V3> {
  const s = await page.evaluate(() => window.__hew_test!.getCameraState())
  return unit(sub(s.eye, s.target))
}

async function expectUprightFrom(page: Page, dir: V3): Promise<void> {
  const want = unit(dir)
  await expect
    .poll(async () => {
      const d = await lookingFrom(page)
      const up = (await page.evaluate(() => window.__hew_test!.getCameraState())).up
      return Math.hypot(...sub(d, want)) < 0.01 && up[0] === 0 && up[1] === 0 && up[2] === 1
    }, { timeout: 8000 })
    .toBe(true)
}

/** Wait until the turn has moved the screen's up part of the way over. */
async function midTurn(page: Page): Promise<void> {
  await page.waitForFunction(
    () => {
      const s = window.__samples!.at(-1)!
      return s.up[2] > -0.7 && s.up[2] < 0.7
    },
    null,
    { timeout: 8000 },
  )
}

test.describe('a die turn from an inverted view', () => {
  for (const { name, eye, clicked, to } of [
    { name: 'to the clicked face', eye: [3, -9, 2] as V3, clicked: 'front', to: [0, -1, 0] as V3 },
    { name: 'to the opposite face', eye: [0, 9, 0] as V3, clicked: 'back', to: [0, -1, 0] as V3 },
  ]) {
    test(`eases upright ${name}`, async ({ page }) => {
      await setup(page)
      await invertedFrom(page, eye)
      await record(page)
      await click(page, face(page, clicked))
      await expectUprightFrom(page, to)
      const ups = await screenUps(page)
      expect(ups[0]![2]).toBeLessThan(-0.9)
      expect(largestStep(ups)).toBeLessThan(45)
    })
  }

  test('jumps when view changes are not animated', async ({ page }) => {
    await page.addInitScript(() => localStorage.setItem('hew.settings.animateViewChanges', 'false'))
    await setup(page)
    await invertedFrom(page, [0, 9, 0])
    await record(page)
    await click(page, face(page, 'back'))
    await expectUprightFrom(page, [0, -1, 0])
    expect(largestStep(await screenUps(page))).toBeGreaterThan(150)
  })
})

test.describe('a view change that interrupts another starts from where it is', () => {
  for (const { name, second, to } of [
    { name: 'a die click', second: (page: Page) => click(page, face(page, 'right')), to: [1, 0, 0] as V3 },
    { name: 'Home', second: (page: Page) => page.getByTestId('view-die-home').click(), to: null },
  ]) {
    test(name, async ({ page }) => {
      await setup(page)
      await invertedFrom(page, [5, -8, 3])
      await record(page)
      await click(page, face(page, 'front'))
      await midTurn(page)
      await second(page)
      if (to !== null) await expectUprightFrom(page, to)
      else {
        await expect
          .poll(async () => (await page.evaluate(() => window.__hew_test!.getCameraState())).up, { timeout: 8000 })
          .toEqual([0, 0, 1])
      }
      const ups = await screenUps(page)
      expect(largestStep(ups)).toBeLessThan(45)
    })
  }
})

test('the die step triangles turn an inverted view the way they point', async ({ page }) => {
  await setup(page)
  // Upside down in front of the model, the screen's right is world -X.
  await invertedFrom(page, [0, -9, 0])
  await click(page, page.getByTestId('view-die-step-right'))
  await expectUprightFrom(page, [-1, 0, 0])
  // The screen's top is then world -Z: the up triangle goes underneath.
  await invertedFrom(page, [0, -9, 0])
  await click(page, page.getByTestId('view-die-step-up'))
  await expect.poll(async () => (await lookingFrom(page))[2], { timeout: 8000 }).toBeLessThan(-0.99)
})

test('a Scene saved inverted applies inverted and reads as unchanged', async ({ page }) => {
  await setup(page)
  await invertedFrom(page, [3, -9, 2])
  await page.getByRole('button', { name: 'Add Scene' }).first().click()
  await page.keyboard.press('Escape')
  const row = page.getByTestId('scene-row').first()
  await expect(row).toHaveAttribute('data-drifted', 'false')
  await page.evaluate(() =>
    window.__hew_test!.setCamera({ position: [0, -9, 1], target: [0, 0, 0], up: [0, 0, 1], fovDeg: 45 }),
  )
  await expect(row).toHaveAttribute('data-drifted', 'true', { timeout: 5_000 })
  await row.click()
  await expect
    .poll(async () => Math.hypot(...sub((await page.evaluate(() => window.__hew_test!.getCameraState())).eye, [3, -9, 2])), { timeout: 8000 })
    .toBeLessThan(1e-3)
  await expect(row).toHaveAttribute('data-drifted', 'false', { timeout: 5_000 })
  expect((await page.evaluate(() => window.__hew_test!.getCameraState())).up[2]).toBeLessThan(-0.9)
  // Drift is judged again once the camera has settled; it still holds.
  await page.waitForTimeout(600)
  await expect(row).toHaveAttribute('data-drifted', 'false')
})

test('the camera reads upright after an inverted pose is turned over in place', async ({ page }) => {
  await setup(page)
  const pose = { projection: 'perspective' as const, fovDeg: 45, eye: [3, -9, 2] as V3, target: [0, 0, 0] as V3 }
  await page.evaluate((p) => window.__hew_test!.applyCameraState({ ...p, up: [0, 0, -1] }), pose)
  expect((await page.evaluate(() => window.__hew_test!.getCameraState())).up[2]).toBe(-1)
  await page.evaluate((p) => window.__hew_test!.setCamera({ position: p.eye, target: p.target, up: [0, 0, 1], fovDeg: 45 }), pose)
  expect((await page.evaluate(() => window.__hew_test!.getCameraState())).up).toEqual([0, 0, 1])
})

/** A 1 m cube as ASCII STL. */
function asciiCube(): string {
  const quads: V3[][] = [
    [[0, 0, 0], [0, 1, 0], [1, 1, 0], [1, 0, 0]],
    [[0, 0, 1], [1, 0, 1], [1, 1, 1], [0, 1, 1]],
    [[0, 0, 0], [1, 0, 0], [1, 0, 1], [0, 0, 1]],
    [[1, 0, 0], [1, 1, 0], [1, 1, 1], [1, 0, 1]],
    [[1, 1, 0], [0, 1, 0], [0, 1, 1], [1, 1, 1]],
    [[0, 1, 0], [0, 0, 0], [0, 0, 1], [0, 1, 1]],
  ]
  const facet = (a: V3, b: V3, c: V3): string =>
    `facet normal 0 0 0\nouter loop\n${[a, b, c].map((v) => `vertex ${v.join(' ')}`).join('\n')}\nendloop\nendfacet\n`
  return `solid cube\n${quads.map(([a, b, c, d]) => facet(a!, b!, c!) + facet(a!, c!, d!)).join('')}endsolid cube\n`
}

/** Drag the orbit over the top of the model until the view is inverted. */
async function orbitOverTheTop(page: Page): Promise<void> {
  const box = (await page.locator('canvas').first().boundingBox())!
  const cx = box.x + box.width / 2
  const up = (): Promise<number> => page.evaluate(() => window.__hew_test!.getCameraState().up[2])
  for (let i = 0; i < 6 && (await up()) > 0; i++) {
    await page.mouse.move(cx, box.y + box.height * 0.3)
    await page.mouse.down({ button: 'middle' })
    await page.mouse.move(cx, box.y + box.height * 0.55, { steps: 10 })
    await page.mouse.up({ button: 'middle' })
  }
  expect(await up()).toBe(-1)
}

async function clickFileMenu(page: Page, item: RegExp): Promise<void> {
  const bar = page.getByTestId('menu-bar')
  await bar.getByRole('button', { name: 'File', exact: true }).click()
  await bar.getByText(item).click()
}

test('a document without a saved camera starts upright, imported or new', async ({ page }) => {
  await setup(page)
  const upNow = (): Promise<V3> => page.evaluate(() => window.__hew_test!.getCameraState().up)
  const discard = page.getByRole('button', { name: /^Don.t Save$/ })

  await orbitOverTheTop(page)
  // Chromium opens files through the File System Access picker; hand it the
  // cube.
  await page.evaluate((stl) => {
    const bytes = new TextEncoder().encode(stl)
    // @ts-expect-error test override of the File System Access API
    window.showOpenFilePicker = async () => [{ getFile: async () => ({ name: 'cube.stl', arrayBuffer: async () => bytes.buffer }) }]
  }, asciiCube())
  await clickFileMenu(page, /^Import…$/)
  // Importing replaces the unsaved document.
  if (await discard.isVisible({ timeout: 3_000 }).catch(() => false)) await discard.click()
  await page.getByRole('dialog', { name: /stl import units/i }).getByRole('button', { name: /^import$/i }).click()
  const ok = page.getByRole('button', { name: 'OK', exact: true })
  await ok.click()
  await expect.poll(upNow).toEqual([0, 0, 1])

  await orbitOverTheTop(page)
  await clickFileMenu(page, /^New$/)
  if (await discard.isVisible({ timeout: 3_000 }).catch(() => false)) await discard.click()
  await expect.poll(upNow).toEqual([0, 0, 1])
})
