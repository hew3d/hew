import { test, expect, type Page } from '@playwright/test'

/**
 * Reflective materials, pixel bounds (docs/design/reflective-materials.md,
 * sections D1, D5, D6, D7, D21; work package E0).
 *
 * Every check reads real pixels through `__hew_test.pixelColorAt`, which
 * renders a frame and reads the WebGL buffer. Boxes are drawn through the
 * harness (`drawBox`, for bounds and pixels); materials, painting and PBR are
 * set through the live API (`hew.material.create`, `hew.material.paint`,
 * `hew.material.set_pbr`, `hew.material.set_opacity`), because the preset row
 * does not exist yet and the harness and live id spaces do not match. The numbers in D5 and D6 are copied as
 * written. Where the design gives no number (D7 x-ray, the Mirror on/off
 * difference) the threshold is E0's own and is named in the test.
 *
 * "Pure white" means all three channels read 255. A face's pixels are a
 * GRID x GRID sample laid over the face, so "more than 2%" is "more than 2 of
 * 100 samples".
 */

declare global {
  interface Window {
    __hew_test?: import('../src/test/harness').HewTestHarness
  }
}

type Rgb = { r: number; g: number; b: number }
type Bounds = [number, number, number, number, number, number]

/** Samples per side of the grid laid over a face (GRID x GRID samples). */
const GRID = 10

/** The D21 preset table, copied as written. */
const PRESETS = [
  { name: 'Mirror', alpha: 255, metallic: 1.0, roughness: 0.0 },
  { name: 'Glass', alpha: 64, metallic: 0.0, roughness: 0.0 },
  { name: 'Water', alpha: 178, metallic: 0.5, roughness: 0.05 },
  { name: 'Polished metal', alpha: 255, metallic: 1.0, roughness: 0.25 },
  { name: 'Matte', alpha: 255, metallic: 0.0, roughness: 1.0 },
] as const

test.beforeEach(async ({ page }) => {
  // Light theme, as D5 and D6 specify. Set before the first load so the
  // first frame is already light.
  await page.addInitScript(() => localStorage.setItem('hew.settings.theme', 'light'))
  await page.goto('/')
  await page.waitForFunction(() => window.__hew_test?.isReady() === true, null, { timeout: 15_000 })
})

/** Sends one live-API call; the reply must not be an error. */
async function api(page: Page, method: string, params: Record<string, unknown>): Promise<void> {
  const reply = await page.evaluate(
    ({ method, params }) => window.__hew_test!.apiDispatch({ method, params }),
    { method, params },
  )
  expect(reply, `${method} answered an error`).not.toHaveProperty('error')
}

/** Creates a palette material through the live API, so the id is one the
 *  live `hew.material.*` calls accept (the harness's `addMaterial` handle is not). */
async function addColor(page: Page, name: string, rgb: [number, number, number]): Promise<string> {
  const reply = await page.evaluate(
    ({ name, rgb }) => window.__hew_test!.apiDispatch({ method: 'hew.material.create', params: { name, color: [rgb[0], rgb[1], rgb[2], 255] } }),
    { name, rgb },
  )
  expect(reply, 'hew.material.create answered an error').not.toHaveProperty('error')
  const material = (reply as unknown as { result: { results: { material: string }[] } }).result.results[0]?.material
  expect(material, 'hew.material.create returned a material id').toBeTruthy()
  return material as string
}

/** A box's two ids: `harness` (kernel handle, for bounds and pixels) and
 *  `live` (the `obj_*` id the live API paints with). */
interface BoxIds {
  harness: string
  live: string
}

/** Draws a box through the harness, then reads its live id: the last `obj_*`
 *  id in the scene listing, which is the one just created. */
async function boxAt(page: Page, p0: [number, number], p1: [number, number], height: number): Promise<BoxIds> {
  const harness = await page.evaluate(
    ({ p0, p1, height }) => window.__hew_test!.drawBox([p0[0], p0[1], 0], [p1[0], p1[1], 0], height),
    { p0, p1, height },
  )
  const scene = await page.evaluate(() => window.__hew_test!.apiDispatch({ method: 'hew.query.scene' }))
  const ids = JSON.stringify(scene).match(/obj_[0-9a-z]+/g) ?? []
  expect(ids.length, 'the scene lists the new box').toBeGreaterThan(0)
  return { harness, live: ids[ids.length - 1] }
}

async function paint(page: Page, box: BoxIds, material: string): Promise<void> {
  await api(page, 'hew.material.paint', { id: box.live, material })
}

async function setRealistic(page: Page, on: boolean): Promise<void> {
  await page.evaluate((on) => window.__hew_test!.setRealisticMaterials(on), on)
}

async function boundsOf(page: Page, box: BoxIds): Promise<Bounds> {
  return page.evaluate((id) => window.__hew_test!.getObjectBounds(id), box.harness) as Promise<Bounds>
}

/** Looks straight down at the top of every box in `boxes`, from above. */
async function lookDown(page: Page, boxes: Bounds[]): Promise<void> {
  const x0 = Math.min(...boxes.map((b) => b[0]))
  const y0 = Math.min(...boxes.map((b) => b[1]))
  const x1 = Math.max(...boxes.map((b) => b[3]))
  const y1 = Math.max(...boxes.map((b) => b[4]))
  const top = Math.max(...boxes.map((b) => b[5]))
  const position: [number, number, number] = [(x0 + x1) / 2, (y0 + y1) / 2, top + 10]
  const target: [number, number, number] = [(x0 + x1) / 2, (y0 + y1) / 2, top]
  const up: [number, number, number] = [0, 1, 0]
  await page.evaluate(
    ({ position, target, up }) => window.__hew_test!.setCamera({ position, target, up, fovDeg: 45 }),
    { position, target, up },
  )
}

/** Pixels across the top face of a box, in a GRID x GRID pattern inside the
 *  face's margins. Every sample must land on the face. */
async function sampleTop(page: Page, bounds: Bounds): Promise<Rgb[]> {
  const samples = await page.evaluate(
    ({ b, n }) => {
      const h = window.__hew_test!
      const [x0, y0, , x1, y1, z1] = b
      const out: ({ r: number; g: number; b: number } | null)[] = []
      for (let j = 0; j < n; j++) {
        for (let i = 0; i < n; i++) {
          const fx = 0.15 + (0.7 * (i + 0.5)) / n
          const fy = 0.15 + (0.7 * (j + 0.5)) / n
          const p: [number, number, number] = [x0 + (x1 - x0) * fx, y0 + (y1 - y0) * fy, z1]
          out.push(h.pixelColorAt(p))
        }
      }
      return out
    },
    { b: bounds, n: GRID },
  )
  for (const [i, s] of samples.entries()) {
    expect(s, `sample ${i} missed the face`).not.toBeNull()
  }
  return samples as Rgb[]
}

/** Mean over samples of each sample's brightest channel (0 for a miss). */
const meanMaxChannel = (xs: (Rgb | null)[]): number =>
  xs.reduce((a, x) => a + (x === null ? 0 : Math.max(x.r, x.g, x.b)), 0) / xs.length

/** A white material with one D21 preset's alpha and PBR values. */
async function whitePreset(page: Page, preset: (typeof PRESETS)[number]): Promise<string> {
  const material = await addColor(page, `White ${preset.name}`, [255, 255, 255])
  await api(page, 'hew.material.set_opacity', { material, alpha: preset.alpha })
  await api(page, 'hew.material.set_pbr', { material, metallic: preset.metallic, roughness: preset.roughness })
  return material
}

/** Samples on a box's front face (the face at its minimum y, seen from -y). */
async function sampleFront(page: Page, bounds: Bounds): Promise<Rgb[]> {
  const samples = await page.evaluate(
    ({ b, n }) => {
      const h = window.__hew_test!
      const [x0, y0, z0, x1, , z1] = b
      const out: ({ r: number; g: number; b: number } | null)[] = []
      for (let j = 0; j < n; j++) {
        for (let i = 0; i < n; i++) {
          const fx = 0.15 + (0.7 * (i + 0.5)) / n
          const fz = 0.15 + (0.7 * (j + 0.5)) / n
          const p: [number, number, number] = [x0 + (x1 - x0) * fx, y0, z0 + (z1 - z0) * fz]
          out.push(h.pixelColorAt(p))
        }
      }
      return out
    },
    { b: bounds, n: GRID },
  )
  for (const [i, s] of samples.entries()) {
    expect(s, `front sample ${i} missed the face`).not.toBeNull()
  }
  return samples as Rgb[]
}

const maxDiff = (a: Rgb, b: Rgb): number =>
  Math.max(Math.abs(a.r - b.r), Math.abs(a.g - b.g), Math.abs(a.b - b.b))
const isPureWhite = (c: Rgb): boolean => c.r === 255 && c.g === 255 && c.b === 255
const luminance = (c: Rgb): number => (c.r + c.g + c.b) / 3

test('D5: a reflective metallic-0 roughness-0.99 face reads within 6 levels of a plain face of the same color', async ({ page }) => {
  const plain = await addColor(page, 'Plain', [200, 200, 200])
  const satin = await addColor(page, 'Satin', [200, 200, 200])
  await api(page, 'hew.material.set_pbr', { material: satin, metallic: 0, roughness: 0.99 })

  const left = await boxAt(page, [0, 0], [2, 2], 1)
  const right = await boxAt(page, [3, 0], [5, 2], 1)
  await paint(page, left, plain)
  await paint(page, right, satin)

  await setRealistic(page, true)
  const bl = await boundsOf(page, left)
  const br = await boundsOf(page, right)
  await lookDown(page, [bl, br])

  const a = await sampleTop(page, bl)
  const b = await sampleTop(page, br)
  const worst = Math.max(...a.map((s, i) => maxDiff(s, b[i])))
  expect(worst, 'worst per-channel gap between the plain and the satin face').toBeLessThanOrEqual(6)
})

test('D5: no preset on a white base puts more than 2% of a face at pure white', async ({ page }) => {
  test.setTimeout(240_000)
  // Mirror, Polished metal and Water: a face square to the camera, on a
  // top-down view. Glass: square to the camera too, but its front face,
  // read at its preset alpha over a dark object behind it. Matte is exempt:
  // a map-less Matte is plain and renders 255 by design (the plain on/off
  // test covers it).
  await setRealistic(page, true)
  const shares: Record<string, number> = {}
  const whiteShare = (xs: Rgb[]): number => xs.filter(isPureWhite).length / xs.length

  const top = await boxAt(page, [10, 0], [12, 2], 1)
  const topBounds = await boundsOf(page, top)
  await lookDown(page, [topBounds])
  for (const preset of PRESETS) {
    if (preset.name === 'Glass' || preset.name === 'Matte') continue
    await paint(page, top, await whitePreset(page, preset))
    shares[preset.name] = whiteShare(await sampleTop(page, topBounds))
  }

  const backdrop = await boxAt(page, [-3, -3.0], [3, 3], 2.5)
  const pane = await boxAt(page, [-2, -3.2], [2, -3.1], 2)
  await paint(page, backdrop, await addColor(page, 'Backdrop', [0, 0, 0]))
  const glassPreset = PRESETS.find((p) => p.name === 'Glass')!
  await paint(page, pane, await whitePreset(page, glassPreset))
  await page.evaluate(() =>
    window.__hew_test!.setCamera({ position: [0, -13.2, 1], target: [0, -3.2, 1], up: [0, 0, 1], fovDeg: 45 }),
  )
  shares['Glass'] = whiteShare(await sampleFront(page, await boundsOf(page, pane)))

  // Every preset is measured before any fails, so one run shows all four.
  const over = Object.entries(shares).filter(([, share]) => share > 0.02)
  expect(over, 'presets with more than 2% of the face at pure white').toEqual([])
})

test('D6: a black glass at metallic 0 roughness 0 reads within 10 levels at alpha 64 of alpha 255, at a grazing angle', async ({ page }) => {
  const backdropMaterial = await addColor(page, 'Backdrop', [0, 0, 0])
  const glass = await addColor(page, 'Black glass', [0, 0, 0])
  await api(page, 'hew.material.set_pbr', { material: glass, metallic: 0, roughness: 0 })

  // A black object behind a thin black pane, facing a camera that sees the
  // pane's front face at a grazing angle.
  const backdrop = await boxAt(page, [-3, -3.0], [3, 3], 2.5)
  const pane = await boxAt(page, [-2, -3.2], [2, -3.1], 2)
  expect(backdrop.live).not.toBe(pane.live)
  await paint(page, backdrop, backdropMaterial)
  await paint(page, pane, glass)

  await page.evaluate(() =>
    window.__hew_test!.setCamera({ position: [-12, -4.6, 1.0], target: [0, -3.2, 1.0], up: [0, 0, 1], fovDeg: 45 }),
  )
  await setRealistic(page, true)

  // Nine points on the pane's front face around its centre (y = -3.2 is the
  // face plane; the pane is 0.1 thick).
  const points: [number, number, number][] = []
  for (const x of [-0.4, 0, 0.4]) for (const z of [0.8, 1.0, 1.2]) points.push([x, -3.2, z])
  const read = (): Promise<(Rgb | null)[]> =>
    page.evaluate((pts) => pts.map((p) => window.__hew_test!.pixelColorAt(p as [number, number, number])), points)

  await api(page, 'hew.material.set_opacity', { material: glass, alpha: 255 })
  const opaque = await read()
  await api(page, 'hew.material.set_opacity', { material: glass, alpha: 64 })
  const translucent = await read()

  // Non-vacuity: with no reflection both readings would be black and pass.
  expect(meanMaxChannel(opaque), 'mean brightest channel at alpha 255, above black').toBeGreaterThanOrEqual(40)

  for (const [i, o] of opaque.entries()) {
    expect(o, `sample ${i} at alpha 255 missed the pane`).not.toBeNull()
    expect(translucent[i], `sample ${i} at alpha 64 missed the pane`).not.toBeNull()
    expect(maxDiff(o as Rgb, translucent[i] as Rgb), `sample ${i}: alpha 64 against alpha 255`).toBeLessThanOrEqual(10)
  }
})

test('a plain material looks identical with realistic materials on and off', async ({ page }) => {
  const plain = await addColor(page, 'Plain', [200, 200, 200])
  const box = await boxAt(page, [0, 0], [2, 2], 1)
  await paint(page, box, plain)
  const bounds = await boundsOf(page, box)
  await lookDown(page, [bounds])

  await setRealistic(page, true)
  const on = await sampleTop(page, bounds)
  await setRealistic(page, false)
  const off = await sampleTop(page, bounds)

  expect(off).toEqual(on)
})

test('a Mirror face (metallic 1, roughness 0) reads differently with realistic materials on and off', async ({ page }) => {
  const mirror = await addColor(page, 'Mirror', [255, 255, 255])
  await api(page, 'hew.material.set_opacity', { material: mirror, alpha: 255 })
  await api(page, 'hew.material.set_pbr', { material: mirror, metallic: 1, roughness: 0 })
  const box = await boxAt(page, [0, 0], [2, 2], 1)
  await paint(page, box, mirror)
  const bounds = await boundsOf(page, box)
  await lookDown(page, [bounds])

  await setRealistic(page, true)
  const on = await sampleTop(page, bounds)
  await setRealistic(page, false)
  const off = await sampleTop(page, bounds)

  // E0's own threshold: a difference beyond the D5 seam tolerance of 6 levels.
  const worst = Math.max(...on.map((s, i) => maxDiff(s, off[i])))
  expect(worst, 'worst per-channel gap between on and off').toBeGreaterThan(6)
})

test('D7: x-ray fades a reflective face, reflection included', async ({ page }) => {
  // The reflection must be the only light on the face: a black reflective
  // pane (metallic 0, roughness 0) in front of a black object, read at a
  // grazing angle, as in the D6 setup. X-ray fades toward what is behind, so
  // against a dark backdrop it can only dim the face.
  const backdropMaterial = await addColor(page, 'Backdrop', [0, 0, 0])
  const glass = await addColor(page, 'Black glass', [0, 0, 0])
  await api(page, 'hew.material.set_pbr', { material: glass, metallic: 0, roughness: 0 })
  await api(page, 'hew.material.set_opacity', { material: glass, alpha: 255 })

  const backdrop = await boxAt(page, [-3, -3.0], [3, 3], 2.5)
  const pane = await boxAt(page, [-2, -3.2], [2, -3.1], 2)
  await paint(page, backdrop, backdropMaterial)
  await paint(page, pane, glass)

  await page.evaluate(() =>
    window.__hew_test!.setCamera({ position: [-12, -4.0, 1.0], target: [0, -3.2, 1.0], up: [0, 0, 1], fovDeg: 45 }),
  )
  await setRealistic(page, true)

  const points: [number, number, number][] = []
  for (const x of [-0.4, 0, 0.4]) for (const z of [0.8, 1.0, 1.2]) points.push([x, -3.2, z])
  const read = (): Promise<Rgb[]> =>
    page.evaluate((pts) => {
      const out: ({ r: number; g: number; b: number } | null)[] = []
      for (const p of pts) out.push(window.__hew_test!.pixelColorAt(p as [number, number, number]))
      return out
    }, points).then((xs) => {
      for (const [i, x] of xs.entries()) expect(x, `sample ${i} missed the pane`).not.toBeNull()
      return xs as Rgb[]
    })
  const mean = (xs: Rgb[]) => xs.reduce((a, x) => a + luminance(x), 0) / xs.length

  const shaded = await read()
  // Non-vacuity: with no reflection the face reads black, and the fade check
  // below would pass trivially.
  expect(meanMaxChannel(shaded), 'mean brightest channel, shaded, above black').toBeGreaterThanOrEqual(40)

  await page.evaluate(() => window.__hew_test!.setRenderMode('xray'))
  const xray = await read()
  expect(mean(shaded) - mean(xray), 'drop in mean luminance, shaded to x-ray').toBeGreaterThan(6)
})

// D5 states the bound for "the same color", not for one color. The same face is
// painted both ways, so position and view are the same for the two readings.
for (const seam of [
  { rgb: [0, 0, 0] as [number, number, number], alpha: 255 },
  { rgb: [180, 120, 60] as [number, number, number], alpha: 255 },
  { rgb: [0, 0, 0] as [number, number, number], alpha: 64 },
]) {
  test(`D5: the 99 to 100 roughness seam stays within 6 levels for color ${seam.rgb.join(',')} at alpha ${seam.alpha}`, async ({ page }) => {
    const material = await addColor(page, 'Seam', seam.rgb)
    await api(page, 'hew.material.set_opacity', { material, alpha: seam.alpha })
    const box = await boxAt(page, [0, 0], [2, 2], 1)
    await paint(page, box, material)
    await setRealistic(page, true)
    const bounds = await boundsOf(page, box)
    await lookDown(page, [bounds])

    await api(page, 'hew.material.set_pbr', { material, metallic: 0, roughness: 0.99 })
    const reflective = await sampleTop(page, bounds)
    await api(page, 'hew.material.set_pbr', { material, metallic: 0, roughness: 1 })
    const plain = await sampleTop(page, bounds)

    const worst = Math.max(...reflective.map((s, i) => maxDiff(s, plain[i])))
    expect(worst, 'worst per-channel gap between roughness 0.99 and the plain look').toBeLessThanOrEqual(6)
  })
}

// The same seam on the metallic side: metallic 0 at roughness 1 is plain,
// metallic 0.01 is reflective.
for (const rgb of [[0, 0, 0], [180, 120, 60]] as [number, number, number][]) {
  test(`D5: the metallic 0 to 0.01 seam at roughness 1 stays within 6 levels for color ${rgb.join(',')}`, async ({ page }) => {
    const material = await addColor(page, 'Metal seam', rgb)
    const box = await boxAt(page, [0, 0], [2, 2], 1)
    await paint(page, box, material)
    await setRealistic(page, true)
    const bounds = await boundsOf(page, box)
    await lookDown(page, [bounds])

    await api(page, 'hew.material.set_pbr', { material, metallic: 0.01, roughness: 1 })
    const reflective = await sampleTop(page, bounds)
    await api(page, 'hew.material.set_pbr', { material, metallic: 0, roughness: 1 })
    const plain = await sampleTop(page, bounds)

    const worst = Math.max(...reflective.map((s, i) => maxDiff(s, plain[i])))
    expect(worst, 'worst per-channel gap between metallic 0.01 and the plain look').toBeLessThanOrEqual(6)
  })
}
