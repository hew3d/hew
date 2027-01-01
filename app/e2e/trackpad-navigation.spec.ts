import { test, expect, type Page } from '@playwright/test'

declare global {
  interface Window {
    __hew_test?: import('../src/test/harness').HewTestHarness
  }
}

/**
 * Trackpad navigation (Settings ▸ View, off by default): with it on, a
 * two-finger scroll orbits and Shift plus scroll pans; everything else
 * reaches the wheel as it always has. Wheel events go through the browser's
 * input pipeline, except where a case needs two of them closer together than
 * the pipeline promises. A mouse wheel sends the same events, so it orbits
 * too.
 */

const SETTING = 'hew.settings.trackpadNavigation'

type Vec3 = [number, number, number]

/** `on` null leaves the setting unstored, as in a fresh profile. */
async function setup(page: Page, on: boolean | null = true, extra: Record<string, string> = {}): Promise<void> {
  await page.addInitScript(
    (entries) => {
      for (const [k, v] of entries) localStorage.setItem(k, v)
    },
    Object.entries({ ...(on === null ? {} : { [SETTING]: String(on) }), ...extra }),
  )
  await page.goto('/')
  await page.waitForFunction(() => window.__hew_test?.isReady() === true, null, { timeout: 20_000 })
  await page.evaluate(() => {
    const t = window.__hew_test!
    t.drawBox([0, 0, 0], [2, 2, 0], 1)
    t.setCamera({ position: [6, -6, 5], target: [1, 1, 0.5], up: [0, 0, 1], fovDeg: 45 } as never)
  })
  await page.waitForTimeout(150)
}

/** Change the setting in the running app. The app reads storage once, at load,
 *  and after that hears of a change made in another window through the
 *  `storage` event; a write alone would leave it as it was. */
async function switchSetting(page: Page, on: boolean): Promise<void> {
  await page.evaluate(
    ([key, newValue]) => {
      localStorage.setItem(key, newValue)
      window.dispatchEvent(new StorageEvent('storage', { key, newValue }))
    },
    [SETTING, String(on)],
  )
}

const camera = (page: Page) => page.evaluate(() => window.__hew_test!.getCameraState())
type Cam = Awaited<ReturnType<typeof camera>>

async function canvasBox(page: Page) {
  const box = await page.locator('canvas').first().boundingBox()
  if (box === null) throw new Error('no canvas')
  return box
}

async function park(page: Page): Promise<{ x: number; y: number }> {
  const box = await canvasBox(page)
  const p = { x: box.x + box.width / 2, y: box.y + box.height / 2 }
  await page.mouse.move(p.x, p.y)
  return p
}

/** One scroll gesture: `ticks` wheel events, then the quiet that ends it. */
async function scroll(page: Page, dx: number, dy: number, ticks = 1, held: string[] = []): Promise<void> {
  for (const k of held) await page.keyboard.down(k)
  for (let i = 0; i < ticks; i++) await page.mouse.wheel(dx, dy)
  for (const k of [...held].reverse()) await page.keyboard.up(k)
  await page.waitForTimeout(400)
}

const sub = (a: number[], b: number[]): Vec3 => [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
const len = (a: number[]) => Math.hypot(a[0], a[1], a[2])
const dot = (a: number[], b: number[]) => a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
const dir = (c: Cam): Vec3 => {
  const d = sub(c.target, c.eye)
  const l = len(d)
  return [d[0] / l, d[1] / l, d[2] / l]
}
const turned = (a: Cam, b: Cam) => len(sub(dir(a), dir(b)))
const moved = (a: Cam, b: Cam) => len(sub(b.eye, a.eye))
/** How much of the eye's travel lies along the view direction, 0 to 1. */
const alongView = (a: Cam, b: Cam) => Math.abs(dot(sub(b.eye, a.eye), dir(a))) / moved(a, b)

function expectZoomedIn(before: Cam, after: Cam): void {
  expect(turned(before, after)).toBeLessThan(0.05)
  expect(moved(before, after)).toBeGreaterThan(0.1)
  expect(alongView(before, after)).toBeGreaterThan(0.95)
}

test('off by default: a scroll zooms', async ({ page }) => {
  await setup(page, null)
  expect(await page.evaluate((k) => localStorage.getItem(k), SETTING)).toBeNull()
  await park(page)
  const before = await camera(page)
  await scroll(page, 0, -100)
  expectZoomedIn(before, await camera(page))
})

// The cases below that compare on with off rely on this switch.
test('the setting takes effect in the running app, both ways', async ({ page }) => {
  await setup(page, false)
  await park(page)
  const start = await camera(page)
  await switchSetting(page, true)
  await scroll(page, 60, 0)
  const orbited = await camera(page)
  expect(turned(start, orbited)).toBeGreaterThan(0.1)
  await switchSetting(page, false)
  await scroll(page, 0, -100)
  expectZoomedIn(orbited, await camera(page))
})

test('on: a scroll orbits, and does not zoom', async ({ page }) => {
  await setup(page)
  await park(page)
  const before = await camera(page)
  await scroll(page, 60, 0)
  const after = await camera(page)
  expect(turned(before, after)).toBeGreaterThan(0.1)
  // A horizontal drag keeps the eye's height and its distance to the pivot.
  expect(after.eye[2]).toBeCloseTo(before.eye[2], 3)
  expect(len(sub(after.eye, after.target))).toBeGreaterThan(1)
  expect(after.up[2]).toBeCloseTo(1, 6)
})

test('on: a scroll acts as a drag by the reversed deltas, as a middle-drag does', async ({ page }) => {
  await setup(page)
  const p = await park(page)
  const start = await camera(page)
  await page.mouse.down({ button: 'middle' })
  await page.mouse.move(p.x - 40, p.y - 30, { steps: 5 })
  await page.mouse.up({ button: 'middle' })
  await page.waitForTimeout(300)
  const dragged = await camera(page)
  await page.evaluate((c) => window.__hew_test!.setCamera({ position: c.eye, target: c.target, up: c.up, fovDeg: c.fovDeg } as never), start)
  await page.mouse.move(p.x, p.y)
  await scroll(page, 40, 30)
  const scrolled = await camera(page)
  expect(turned(dragged, scrolled)).toBeLessThan(1e-3)
})

test('on: scroll orbit does not coast, with coasting on', async ({ page }) => {
  await setup(page, true, { 'hew.settings.smoothCamera': 'true' })
  await park(page)
  await page.mouse.wheel(60, 0)
  await page.waitForTimeout(40)
  const at = await camera(page)
  await page.waitForTimeout(500)
  expect(moved(at, await camera(page))).toBeLessThan(1e-9)
})

test('on: scrolling on past the pole crosses it', async ({ page }) => {
  await setup(page)
  await park(page)
  const box = await canvasBox(page)
  // A whole turn, in two halves: over one pole, then over the other.
  await scroll(page, 0, box.height / 20, 10)
  expect((await camera(page)).up[2]).toBeCloseTo(-1, 6)
  await scroll(page, 0, box.height / 20, 10)
  expect((await camera(page)).up[2]).toBeCloseTo(1, 6)
})

test('on: Shift plus scroll pans', async ({ page }) => {
  await setup(page)
  await park(page)
  const before = await camera(page)
  await scroll(page, 40, 40, 1, ['Shift'])
  const after = await camera(page)
  expect(turned(before, after)).toBeLessThan(1e-6)
  expect(moved(before, after)).toBeGreaterThan(0.1)
  expect(alongView(before, after)).toBeLessThan(1e-3)
})

test('on: Zoom tool in perspective, Shift plus scroll sets the field of view', async ({ page }) => {
  await setup(page)
  await page.keyboard.press('z')
  await park(page)
  const before = await camera(page)
  await scroll(page, 0, -100, 1, ['Shift'])
  const after = await camera(page)
  expect(Math.abs(after.fovDeg - before.fovDeg)).toBeGreaterThan(0.5)
  expect(moved(before, after)).toBeLessThan(1e-9)
})

test('on: Zoom tool in parallel projection, Shift plus scroll pans', async ({ page }) => {
  await setup(page)
  await page.evaluate(() => window.__hew_test!.toggleProjection())
  await page.keyboard.press('z')
  await park(page)
  const before = await camera(page)
  await scroll(page, 40, 40, 1, ['Shift'])
  const after = await camera(page)
  expect(turned(before, after)).toBeLessThan(1e-6)
  expect(moved(before, after)).toBeGreaterThan(0.05)
})

for (const key of ['Control', 'Alt', 'Meta']) {
  test(`on: ${key} plus scroll is left to the wheel`, async ({ page }) => {
    const run = async (on: boolean): Promise<[Cam, Cam]> => {
      await switchSetting(page, on)
      await page.evaluate(() =>
        window.__hew_test!.setCamera({ position: [6, -6, 5], target: [1, 1, 0.5], up: [0, 0, 1], fovDeg: 45 } as never),
      )
      await park(page)
      const before = await camera(page)
      await scroll(page, 0, -100, 1, [key])
      return [before, await camera(page)]
    }
    await setup(page)
    const [before, withOn] = await run(true)
    const [, withOff] = await run(false)
    expect(turned(before, withOn)).toBeLessThan(0.05)
    expect(moved(withOn, withOff)).toBeLessThan(1e-6)
    if (key === 'Control') expectZoomedIn(before, withOn)
  })
}

test('on: a pending line survives a scroll orbit and a pan, and its preview follows', async ({ page }) => {
  await setup(page)
  await page.keyboard.press('l')
  const box = await canvasBox(page)
  const first = { x: box.x + box.width * 0.2, y: box.y + box.height * 0.75 }
  const second = { x: box.x + box.width * 0.4, y: box.y + box.height * 0.85 }
  await page.mouse.move(first.x, first.y, { steps: 3 })
  await page.mouse.down()
  await page.mouse.up()
  await page.mouse.move(second.x, second.y, { steps: 5 })
  const readout = page.getByTestId('measurement-box')
  await expect(readout).toBeVisible()
  const atRest = await readout.textContent()

  // The pointer does not move: only the camera does.
  await scroll(page, 80, 0)
  const orbited = await readout.textContent()
  expect(orbited).not.toBe(atRest)
  await scroll(page, 60, 0, 1, ['Shift'])
  await expect(readout).toBeVisible()

  const before = await page.evaluate(() => window.__hew_test!.getSketchIds().length)
  await page.mouse.down()
  await page.mouse.up()
  await expect.poll(() => page.evaluate(() => window.__hew_test!.getSketchIds().length)).toBeGreaterThan(before)
  expect(await page.evaluate(() => window.__hew_test!.getLastError())).toBeNull()
})

/** The same events with the setting on and off must leave the same camera. */
async function sameAsOff(page: Page, act: () => Promise<void>, prepare: () => Promise<void>): Promise<void> {
  const run = async (on: boolean): Promise<Cam> => {
    await switchSetting(page, on)
    await prepare()
    await act()
    return camera(page)
  }
  const on = await run(true)
  const off = await run(false)
  expect(moved(on, off)).toBeLessThan(1e-6)
  expect(turned(on, off)).toBeLessThan(1e-6)
  expect(on.fovDeg).toBeCloseTo(off.fovDeg, 9)
}

const resetCamera = (page: Page) =>
  page.evaluate(() =>
    window.__hew_test!.setCamera({ position: [6, -6, 1.7], target: [1, 1, 1.7], up: [0, 0, 1], fovDeg: 45 } as never),
  )

for (const tool of ['Walk', 'Look Around', 'Position Camera']) {
  test(`on: in ${tool}, a scroll does what it does with the setting off`, async ({ page }) => {
    await setup(page)
    await page.getByRole('button', { name: 'Camera' }).click()
    await page.getByText(tool, { exact: true }).first().click()
    await sameAsOff(
      page,
      async () => {
        await scroll(page, 40, -100)
        await scroll(page, 40, -100, 1, ['Shift'])
      },
      async () => {
        await resetCamera(page)
        await park(page)
      },
    )
  })
}

test('on: in a latched flight, a scroll does what it does with the setting off', async ({ page }) => {
  await page.addInitScript(() => {
    // No pointer lock, so a latched flight's scroll looks around.
    Element.prototype.requestPointerLock = () => Promise.reject(new Error('denied'))
  })
  await setup(page)
  await page.getByRole('button', { name: 'Camera' }).click()
  await page.getByText('Fly', { exact: true }).click()
  await sameAsOff(
    page,
    () => scroll(page, 40, -100),
    async () => {
      await resetCamera(page)
      await park(page)
    },
  )
})

test('on: during a middle-drag, a scroll does what it does with the setting off', async ({ page }) => {
  await setup(page)
  await sameAsOff(
    page,
    async () => {
      await page.mouse.down({ button: 'middle' })
      await scroll(page, 40, -100)
      await page.mouse.up({ button: 'middle' })
    },
    async () => {
      await resetCamera(page)
      await park(page)
    },
  )
})

test('on: a scroll over an overlay inside the viewport leaves the camera', async ({ page }) => {
  await setup(page)
  const die = page.getByTestId('view-die')
  await expect(die).toBeVisible()
  await die.hover()
  const before = await camera(page)
  await scroll(page, 60, 60)
  expect(moved(before, await camera(page))).toBeLessThan(1e-9)
})

// ---- A modifier held to zoom is not a tap of it ----

for (const key of ['Control', 'Meta']) {
  test(`on: ${key} plus scroll leaves the Line tool's Detached mode alone`, async ({ page }) => {
    await setup(page)
    await page.keyboard.press('l')
    const p = await park(page)
    await page.mouse.move(p.x + 40, p.y + 120, { steps: 3 })
    const hint = page.getByText(/Detach is on/)
    await expect(hint).toHaveCount(0)
    await scroll(page, 0, -100, 1, [key])
    await expect(hint).toHaveCount(0)
    // A tap still toggles it, and from off.
    await page.keyboard.press(key)
    await expect(hint.first()).toBeVisible()
  })
}

test("on: Control plus scroll leaves the Scale tool's anchor alone", async ({ page }) => {
  await setup(page)
  await page.evaluate(() => window.__hew_test!.selectObjects(window.__hew_test!.getObjectIds()))
  await page.waitForFunction(() => window.__hew_test!.getSelection().length === 1)
  await page.keyboard.press('s')
  await page.getByText('Drag a grip').first().waitFor()
  await park(page)
  await scroll(page, 0, 100, 1, ['Control'])

  const box = await canvasBox(page)
  const at = async (world: Vec3) => {
    const p = await page.evaluate((w) => window.__hew_test!.worldToScreen(w), world)
    return { x: box.x + p.x, y: box.y + p.y }
  }
  const grip = await at([2, 1, 0.5])
  const target = await at([4, 1, 0])
  await page.mouse.move(grip.x, grip.y)
  await page.mouse.down()
  await page.mouse.move(target.x, target.y, { steps: 10 })
  await page.mouse.up()
  const bounds = () => page.evaluate(() => window.__hew_test!.getObjectBounds(window.__hew_test!.getObjectIds()[0]))
  await expect.poll(async () => (await bounds())[3]).toBeGreaterThan(2.5)
  // Scaled from the opposite face, not from the center.
  expect((await bounds())[0]).toBeCloseTo(0, 5)
})

// ---- A view change while a scroll is still running ----

/** Looking straight down with the page's top along +Y, as an imported plan
 *  does: an orbit from here must first level the camera. */
const PLAN = { position: [1, 1, 10], target: [1, 1, 0], up: [0, 1, 0], fovDeg: 45 }

test('on: scrolling on after a view change levels the camera, as a new scroll does', async ({ page }) => {
  await setup(page)
  await park(page)
  // In one task, so the events are one gesture however slow the machine is.
  await page.evaluate((plan) => {
    const canvas = document.querySelector('canvas')!
    const r = canvas.getBoundingClientRect()
    const wheel = (): void => {
      canvas.dispatchEvent(new WheelEvent('wheel', {
        deltaX: 30, deltaY: 0, clientX: r.x + r.width / 2, clientY: r.y + r.height / 2, bubbles: true, cancelable: true,
      }))
    }
    wheel()
    window.__hew_test!.setCamera(plan as never)
    wheel()
  }, PLAN)
  await page.waitForTimeout(400)
  const after = await camera(page)
  expect(Math.abs(after.up[2])).toBeCloseTo(1, 6)
  expect(after.eye[2]).toBeGreaterThan(9)
})

test('on: a Scene chosen while a scroll runs on arrives, and the scroll then levels the camera', async ({ page }) => {
  await setup(page, true, {
    'hew.settings.trayLayout': JSON.stringify({ modelInfo: true, objectInfo: true, materials: false, tags: true, scenes: true }),
    'hew.settings.sceneTransitions': 'true',
  })
  const low = await camera(page)
  await page.evaluate((plan) => window.__hew_test!.setCamera(plan as never), PLAN)
  await page.waitForTimeout(150)
  await page.getByRole('button', { name: 'Add Scene' }).first().click()
  await page.keyboard.press('Enter')
  await expect(page.getByTestId('scene-row')).toHaveCount(1)
  await page.evaluate((c) => window.__hew_test!.setCamera({ position: c.eye, target: c.target, up: c.up, fovDeg: c.fovDeg } as never), low)
  await park(page)
  // One scroll event a frame, as a trackpad's momentum sends them.
  await page.evaluate(() => {
    const canvas = document.querySelector('canvas')!
    const r = canvas.getBoundingClientRect()
    const w = window as unknown as { __pump: boolean }
    w.__pump = true
    const step = (): void => {
      if (!w.__pump) return
      canvas.dispatchEvent(new WheelEvent('wheel', {
        deltaX: 2, deltaY: 0, clientX: r.x + r.width / 2, clientY: r.y + r.height / 2, bubbles: true, cancelable: true,
      }))
      requestAnimationFrame(step)
    }
    step()
  })
  await page.waitForTimeout(100)
  expect((await camera(page)).eye[2]).toBeLessThan(6)
  await page.keyboard.press('PageDown')
  await page.waitForTimeout(1500)
  await page.evaluate(() => { (window as unknown as { __pump: boolean }).__pump = false })
  await page.waitForTimeout(300)
  const after = await camera(page)
  expect(after.eye[2]).toBeGreaterThan(9)
  expect(Math.abs(after.up[2])).toBeCloseTo(1, 6)
})
