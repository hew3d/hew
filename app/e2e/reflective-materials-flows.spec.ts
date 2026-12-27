import { test, expect, type Page, type TestInfo } from '@playwright/test'
import { readFileSync } from 'node:fs'
import { expectNoRefusalToast } from './helpers/partLabels'

/**
 * Reflective materials, playtest flows (docs/design/reflective-materials.md,
 * section 8). Covers only the playtest lines a browser probe can check: menu
 * clicks, the preset row and its undo, the stored preference, the command
 * palette, the GPU-profile override, GLB export and import, and pixel reads
 * through `__hew_test.pixelColorAt`. Setup (materials, boxes, paint) goes through
 * the live API and the harness, as in reflective-materials.spec.ts; every
 * assertion reads what the UI shows. The skipped lines are listed in the
 * effort report, not here.
 *
 * Thresholds: the 6-level seam tolerance and the 10-level alpha tolerance are
 * copied from D5 and D6. Where the design gives no number, the threshold is
 * named in the test.
 */

declare global {
  interface Window {
    __hew_test?: import('../src/test/harness').HewTestHarness
  }
}

type Rgb = { r: number; g: number; b: number }
type Bounds = [number, number, number, number, number, number]

const GRID = 10
const PREF_KEY = 'hew.settings.realisticMaterials'
const isMac = process.platform === 'darwin'

/** D21 preset table, as the panel's sliders show it: alpha 0-255, metallic and roughness 0-100. */
const PRESET_ROWS = [
  { name: 'Mirror', alpha: 255, metallic: 100, roughness: 0 },
  { name: 'Glass', alpha: 64, metallic: 0, roughness: 0 },
  { name: 'Water', alpha: 178, metallic: 50, roughness: 5 },
  { name: 'Polished metal', alpha: 255, metallic: 100, roughness: 25 },
  { name: 'Matte', alpha: 255, metallic: 0, roughness: 100 },
] as const

test.beforeEach(async ({ page }) => {
  await page.addInitScript(() => {
    localStorage.setItem('hew.settings.theme', 'light')
    // Chromium's native file pickers cannot be driven from Playwright. With
    // showSaveFilePicker gone the app takes its anchor-download and hidden
    // <input type=file> paths, which Playwright can read and fill.
    Reflect.deleteProperty(window, 'showSaveFilePicker')
    Reflect.deleteProperty(window, 'showOpenFilePicker')
  })
  await page.goto('/')
  await page.waitForFunction(() => window.__hew_test?.isReady() === true, null, { timeout: 15_000 })
})

// ---------------------------------------------------------------- helpers

/** Sends one live-API call; the reply must not be an error. */
async function api(page: Page, method: string, params: Record<string, unknown>): Promise<void> {
  const reply = await page.evaluate(
    ({ method, params }) => window.__hew_test!.apiDispatch({ method, params }),
    { method, params },
  )
  expect(reply, `${method} answered an error`).not.toHaveProperty('error')
}

/** Creates a palette material through the live API. */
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

interface BoxIds {
  harness: string
  live: string
}

/** Draws a box through the harness and reads its live `obj_*` id (the last one listed). */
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

async function boundsOf(page: Page, box: BoxIds): Promise<Bounds> {
  return page.evaluate((id) => window.__hew_test!.getObjectBounds(id), box.harness) as Promise<Bounds>
}

/** Looks straight down at the top of every box in `boxes`. */
async function lookDown(page: Page, boxes: Bounds[]): Promise<void> {
  const x0 = Math.min(...boxes.map((b) => b[0]))
  const y0 = Math.min(...boxes.map((b) => b[1]))
  const x1 = Math.max(...boxes.map((b) => b[3]))
  const y1 = Math.max(...boxes.map((b) => b[4]))
  const top = Math.max(...boxes.map((b) => b[5]))
  const position: [number, number, number] = [(x0 + x1) / 2, (y0 + y1) / 2, top + 10]
  const target: [number, number, number] = [(x0 + x1) / 2, (y0 + y1) / 2, top]
  await page.evaluate(
    ({ position, target }) => window.__hew_test!.setCamera({ position, target, up: [0, 1, 0], fovDeg: 45 }),
    { position, target },
  )
}

/** Grid of samples over a box's top face; every sample must land on the face. */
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
          out.push(h.pixelColorAt([x0 + (x1 - x0) * fx, y0 + (y1 - y0) * fy, z1]))
        }
      }
      return out
    },
    { b: bounds, n: GRID },
  )
  for (const [i, s] of samples.entries()) expect(s, `sample ${i} missed the face`).not.toBeNull()
  return samples as Rgb[]
}

/** Grid of samples over a box's front face (minimum y, seen from -y). */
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
          out.push(h.pixelColorAt([x0 + (x1 - x0) * fx, y0, z0 + (z1 - z0) * fz]))
        }
      }
      return out
    },
    { b: bounds, n: GRID },
  )
  for (const [i, s] of samples.entries()) expect(s, `front sample ${i} missed the face`).not.toBeNull()
  return samples as Rgb[]
}

const maxDiff = (a: Rgb, b: Rgb): number => Math.max(Math.abs(a.r - b.r), Math.abs(a.g - b.g), Math.abs(a.b - b.b))
const worstDiff = (a: Rgb[], b: Rgb[]): number => Math.max(...a.map((s, i) => maxDiff(s, b[i])))
const meanLum = (xs: Rgb[]): number => xs.reduce((a, x) => a + (x.r + x.g + x.b) / 3, 0) / xs.length

async function setRealistic(page: Page, on: boolean): Promise<void> {
  await page.evaluate((on) => window.__hew_test!.setRealisticMaterials(on), on)
}

/** Clicks an entry in a top-level menu bar menu (real clicks). */
async function clickMenu(page: Page, menu: string, item: RegExp): Promise<void> {
  const bar = page.getByTestId('menu-bar')
  await bar.getByRole('button', { name: menu, exact: true }).click()
  await bar.getByText(item).click()
}

/** Opens View and reads the Realistic Materials check mark, then closes the menu. */
async function realisticChecked(page: Page): Promise<boolean> {
  const bar = page.getByTestId('menu-bar')
  await bar.getByRole('button', { name: 'View', exact: true }).click()
  const item = bar.getByText(/^✓?Realistic Materials$/)
  await expect(item).toBeVisible()
  const text = (await item.textContent()) ?? ''
  await page.keyboard.press('Escape')
  await expect(item).toBeHidden()
  return text.startsWith('✓')
}

async function toggleRealisticFromMenu(page: Page): Promise<void> {
  await clickMenu(page, 'View', /^✓?Realistic Materials$/)
}

const storedPref = (page: Page): Promise<string | null> => page.evaluate((k) => localStorage.getItem(k), PREF_KEY)

/** Reveals the Materials tray if collapsed, then selects a swatch by its name. */
async function selectSwatch(page: Page, name: string): Promise<void> {
  const swatch = page.getByTitle(name, { exact: true })
  if (!(await swatch.isVisible().catch(() => false))) {
    await page.getByText('Materials', { exact: true }).first().click()
  }
  await expect(swatch).toBeVisible()
  await swatch.click()
}

const opacitySlider = (page: Page, name: string) => page.getByRole('slider', { name: `Opacity for ${name}`, exact: true })
const metallicSlider = (page: Page, name: string) => page.getByRole('slider', { name: `Metallic for ${name}`, exact: true })
const roughnessSlider = (page: Page, name: string) => page.getByRole('slider', { name: `Roughness for ${name}`, exact: true })
const presetButton = (page: Page, label: string) =>
  page.getByRole('group', { name: 'Presets', exact: true }).getByRole('button', { name: label, exact: true })

/** Reads the three panel values for a material, as the sliders show them. */
async function readPanel(page: Page, name: string): Promise<{ alpha: string; metallic: string; roughness: string }> {
  return {
    alpha: await opacitySlider(page, name).inputValue(),
    metallic: await metallicSlider(page, name).inputValue(),
    roughness: await roughnessSlider(page, name).inputValue(),
  }
}

// ------------------------------------------------------------ line 1 and 28

test('line 1: View > Realistic Materials flips the check mark and the stored preference; the plain face does not change; the choice survives a reload', async ({ page }, info) => {
  const plain = await addColor(page, 'Plain toggle', [200, 200, 200])
  const box = await boxAt(page, [0, 0], [2, 2], 1)
  await paint(page, box, plain)
  const bounds = await boundsOf(page, box)
  await lookDown(page, [bounds])

  const before = await realisticChecked(page)
  const beforeFace = await sampleTop(page, bounds)

  await toggleRealisticFromMenu(page)
  expect(await realisticChecked(page), 'check mark after one toggle').toBe(!before)
  expect(await storedPref(page), 'stored preference after one toggle').toBe(String(!before))
  expect(await sampleTop(page, bounds), 'plain face pixels across the toggle').toEqual(beforeFace)

  // Survives a reload: the mark and the stored value are the same afterwards.
  await page.reload()
  await page.waitForFunction(() => window.__hew_test?.isReady() === true, null, { timeout: 15_000 })
  expect(await realisticChecked(page), 'check mark after reload').toBe(!before)
  expect(await storedPref(page)).toBe(String(!before))

  await expectNoRefusalToast(page, info)
})

test('line 28: with no stored preference and the software GPU override, the mark is unchecked; turning it on stores true and survives reload', async ({ page }, info) => {
  await page.evaluate((k) => {
    localStorage.removeItem(k)
    localStorage.setItem('hew.debug.gpuProfile', 'software')
  }, PREF_KEY)
  await page.reload()
  await page.waitForFunction(() => window.__hew_test?.isReady() === true, null, { timeout: 15_000 })

  expect(await realisticChecked(page), 'software override: mark unchecked').toBe(false)

  await toggleRealisticFromMenu(page)
  expect(await realisticChecked(page), 'after turning it on').toBe(true)
  expect(await storedPref(page)).toBe('true')
  // D20: no warning appears under software GL.
  await expect(page.getByText(/software (WebGL|renderer)/i)).toHaveCount(0)

  await page.reload()
  await page.waitForFunction(() => window.__hew_test?.isReady() === true, null, { timeout: 15_000 })
  expect(await realisticChecked(page), 'after reload').toBe(true)
  expect(await storedPref(page)).toBe('true')

  await expectNoRefusalToast(page, info)
})

// -------------------------------------------------------------- lines 2, 8

test('line 2: a Mirror box reads brighter on its top face than its front face, seen from above', async ({ page }, info) => {
  const mirror = await addColor(page, 'Mirror box', [255, 255, 255])
  await api(page, 'hew.material.set_opacity', { material: mirror, alpha: 255 })
  await api(page, 'hew.material.set_pbr', { material: mirror, metallic: 1, roughness: 0 })
  const box = await boxAt(page, [0, 0], [2, 2], 1)
  await paint(page, box, mirror)
  const bounds = await boundsOf(page, box)

  await setRealistic(page, true)
  await lookDown(page, [bounds])
  const top = await sampleTop(page, bounds)
  // Front face seen from -y, the side the eye sees when the camera is level.
  await page.evaluate(() =>
    window.__hew_test!.setCamera({ position: [1, -8, 0.5], target: [1, 0, 0.5], up: [0, 0, 1], fovDeg: 45 }),
  )
  const front = await sampleFront(page, bounds)

  // Named threshold for this probe (the design says "clearly brighter" without a number).
  expect(meanLum(top) - meanLum(front), 'top minus front mean luminance (probe threshold 10)').toBeGreaterThan(10)
  await expectNoRefusalToast(page, info)
})

test('line 8: a Mirror face shows its reflection with the mode on and today\'s Phong look with it off; the camera does not move', async ({ page }, info) => {
  const mirror = await addColor(page, 'Mirror phong', [255, 255, 255])
  await api(page, 'hew.material.set_opacity', { material: mirror, alpha: 255 })
  await api(page, 'hew.material.set_pbr', { material: mirror, metallic: 1, roughness: 0 })
  const box = await boxAt(page, [0, 0], [2, 2], 1)
  await paint(page, box, mirror)
  const bounds = await boundsOf(page, box)
  await lookDown(page, [bounds])

  const start = await realisticChecked(page)
  if (!start) await toggleRealisticFromMenu(page)
  const camera = await page.evaluate(() => window.__hew_test!.getCamera())
  const on = await sampleTop(page, bounds)

  await toggleRealisticFromMenu(page)
  expect(await realisticChecked(page)).toBe(false)
  const off = await sampleTop(page, bounds)
  expect(worstDiff(on, off), 'mode on against off, Mirror face (probe threshold 6)').toBeGreaterThan(6)

  await toggleRealisticFromMenu(page)
  expect(await realisticChecked(page)).toBe(true)
  expect(await sampleTop(page, bounds), 'reflection returns').toEqual(on)

  expect(await page.evaluate(() => window.__hew_test!.getCamera()), 'camera across the toggles').toEqual(camera)
  await expectNoRefusalToast(page, info)
})

// ------------------------------------------------------------ lines 4, 5, 29

test('line 4: each preset sets its three values on the selected material; Matte matches a plain material of the same color', async ({ page }, info) => {
  const name = 'Preset target'
  const base = await addColor(page, name, [180, 120, 60])
  const box = await boxAt(page, [0, 0], [2, 2], 1)
  await paint(page, box, base)
  await selectSwatch(page, name)
  await expect(presetButton(page, 'Mirror')).toBeEnabled()

  for (const row of PRESET_ROWS) {
    await presetButton(page, row.name).click()
    await expect(opacitySlider(page, name)).toHaveValue(String(row.alpha))
    await expect(metallicSlider(page, name)).toHaveValue(String(row.metallic))
    await expect(roughnessSlider(page, name)).toHaveValue(String(row.roughness))
  }

  // Matte on this material, then a new plain material of the same color, on
  // the same face: a plain face's highlight depends on where it is.
  await presetButton(page, 'Matte').click()
  const bounds = await boundsOf(page, box)
  await lookDown(page, [bounds])
  await setRealistic(page, true)
  const matteFace = await sampleTop(page, bounds)
  await paint(page, box, await addColor(page, 'Plain same color', [180, 120, 60]))
  const plainFace = await sampleTop(page, bounds)
  expect(worstDiff(matteFace, plainFace), 'Matte against a plain same-color face (D5 seam tolerance 6)').toBeLessThanOrEqual(6)

  await expectNoRefusalToast(page, info)
})

test('line 5: after a preset, one Edit > Undo returns the three values and the face; one Redo applies the preset again', async ({ page }, info) => {
  const name = 'Undo target'
  const base = await addColor(page, name, [180, 120, 60])
  const box = await boxAt(page, [0, 0], [2, 2], 1)
  await paint(page, box, base)
  const bounds = await boundsOf(page, box)
  await lookDown(page, [bounds])
  await setRealistic(page, true)
  await selectSwatch(page, name)

  const before = await readPanel(page, name)
  const faceBefore = await sampleTop(page, bounds)

  await presetButton(page, 'Mirror').click()
  await expect(metallicSlider(page, name)).toHaveValue('100')
  expect(await sampleTop(page, bounds), 'the preset changes the face').not.toEqual(faceBefore)

  await clickMenu(page, 'Edit', /^Undo\b/)
  await expect(opacitySlider(page, name)).toHaveValue(before.alpha)
  await expect(metallicSlider(page, name)).toHaveValue(before.metallic)
  await expect(roughnessSlider(page, name)).toHaveValue(before.roughness)
  expect(await sampleTop(page, bounds), 'the face returns after undo').toEqual(faceBefore)

  await clickMenu(page, 'Edit', /^Redo\b/)
  await expect(metallicSlider(page, name)).toHaveValue('100')
  await expect(roughnessSlider(page, name)).toHaveValue('0')
  await expectNoRefusalToast(page, info)
})

test('line 29: with the Default swatch selected, the preset buttons are disabled', async ({ page }, info) => {
  await selectSwatch(page, 'Default (unpainted)')
  for (const row of PRESET_ROWS) {
    await expect(presetButton(page, row.name), `${row.name} is disabled`).toBeDisabled()
  }
  await expectNoRefusalToast(page, info)
})

// ----------------------------------------------------------------- line 9

test('line 9: the command palette runs Toggle Realistic Materials, and the check mark follows', async ({ page }, info) => {
  const before = await realisticChecked(page)
  await page.keyboard.press(isMac ? 'Meta+/' : 'Control+/')
  const search = page.getByRole('textbox', { name: 'Search', exact: true })
  await expect(search).toBeVisible()
  await search.fill('Toggle Realistic Materials')
  await page.keyboard.press('Enter')
  await expect.poll(() => realisticChecked(page)).toBe(!before)
  expect(await storedPref(page)).toBe(String(!before))
  await expectNoRefusalToast(page, info)
})

// -------------------------------------------------------------- lines 6, 7

test('lines 6 and 7: releasing the Roughness slider on a Mirror face commits each value and changes the face; Glass at 99 and 100 read alike', async ({ page }, info) => {
  // Seven face samples, at about 4 s each on WebKit's software renderer.
  test.slow()
  const name = 'Rough target'
  const mirror = await addColor(page, name, [255, 255, 255])
  await api(page, 'hew.material.set_opacity', { material: mirror, alpha: 255 })
  await api(page, 'hew.material.set_pbr', { material: mirror, metallic: 1, roughness: 0 })
  const box = await boxAt(page, [0, 0], [2, 2], 1)
  await paint(page, box, mirror)
  const bounds = await boundsOf(page, box)
  await lookDown(page, [bounds])
  await setRealistic(page, true)
  await selectSwatch(page, name)

  const slider = roughnessSlider(page, name)
  const box2 = await slider.boundingBox()
  expect(box2, 'roughness slider is laid out').not.toBeNull()
  const at = async (fraction: number) => {
    await slider.click({ position: { x: box2!.width * fraction, y: box2!.height / 2 } })
    return Number(await slider.inputValue())
  }

  const faces: Rgb[][] = []
  const values: number[] = []
  for (const fraction of [0.02, 0.5, 0.995]) {
    values.push(await at(fraction))
    faces.push(await sampleTop(page, bounds))
  }
  // The release commits: each click reads back near its position.
  expect(values, 'slider values at 2%, 50%, 99.5% of the track').toEqual([values[0], values[1], values[2]])
  expect(values[0], 'value near 0').toBeLessThanOrEqual(3)
  expect(values[1], 'value near 50').toBeGreaterThanOrEqual(47)
  expect(values[1], 'value near 50').toBeLessThanOrEqual(53)
  expect(values[2], 'value near 100').toBeGreaterThanOrEqual(98)
  expect(worstDiff(faces[0], faces[1]), 'face at roughness near 0 against near 50').toBeGreaterThan(6)
  // Near 100 the face has no sharp reflection left, so 50 and 100 may read the
  // same. The release must still reach the renderer: the same face as the live
  // API gives at roughness 1 with the same metallic.
  await api(page, 'hew.material.set_pbr', { material: mirror, metallic: 1, roughness: 1 })
  expect(await sampleTop(page, bounds), 'the slider release at 100 matches set_pbr roughness 1').toEqual(faces[2])
  await api(page, 'hew.material.set_pbr', { material: mirror, metallic: 1, roughness: 0 })

  // Line 7: Glass at 99 then 100. The face must not jump between them.
  const glass = await addColor(page, 'Rough glass', [0, 0, 0])
  await api(page, 'hew.material.set_opacity', { material: glass, alpha: 64 })
  await api(page, 'hew.material.set_pbr', { material: glass, metallic: 0, roughness: 0 })
  await paint(page, box, glass)
  await selectSwatch(page, 'Rough glass')
  const glassSlider = roughnessSlider(page, 'Rough glass')
  await glassSlider.focus()
  await page.keyboard.press('End')
  await expect(glassSlider).toHaveValue('100')
  await page.keyboard.press('ArrowLeft')
  await expect(glassSlider).toHaveValue('99')
  await page.keyboard.press('ArrowLeft')
  const at98 = await sampleTop(page, bounds)
  await page.keyboard.press('ArrowRight')
  await expect(glassSlider).toHaveValue('99')
  const at99 = await sampleTop(page, bounds)
  await page.keyboard.press('ArrowRight')
  await expect(glassSlider).toHaveValue('100')
  const at100 = await sampleTop(page, bounds)
  expect(worstDiff(at99, at100), 'Glass face at 99 against 100 (probe threshold 6)').toBeLessThanOrEqual(6)
  expect(worstDiff(at98, at99), 'Glass face at 98 against 99 (probe threshold 6)').toBeLessThanOrEqual(6)

  await expectNoRefusalToast(page, info)
})

// -------------------------------------------------------------- line 30

test('line 30: hew.material.set_pbr on a plain material turns the viewport face reflective without another edit', async ({ page }, info) => {
  const plain = await addColor(page, 'Live pbr', [200, 200, 200])
  const box = await boxAt(page, [0, 0], [2, 2], 1)
  await paint(page, box, plain)
  const bounds = await boundsOf(page, box)
  await lookDown(page, [bounds])
  await setRealistic(page, true)

  const before = await sampleTop(page, bounds)
  await api(page, 'hew.material.set_pbr', { material: plain, metallic: 1, roughness: 0 })
  const after = await sampleTop(page, bounds)
  expect(worstDiff(before, after), 'face change after set_pbr (probe threshold 6)').toBeGreaterThan(6)
  await expectNoRefusalToast(page, info)
})

// ------------------------------------------------------------- lines 22, 28

/** A GLB, parsed far enough to read its materials. */
interface GlbMaterial {
  alphaMode?: string
  pbrMetallicRoughness?: { baseColorFactor?: number[]; metallicFactor?: number; roughnessFactor?: number }
}
function glbMaterials(bytes: Buffer): GlbMaterial[] {
  expect(bytes.readUInt32LE(0), 'GLB magic').toBe(0x46546c67)
  const len = bytes.readUInt32LE(12)
  expect(bytes.readUInt32LE(16), 'first chunk is JSON').toBe(0x4e4f534a)
  const json = JSON.parse(bytes.subarray(20, 20 + len).toString('utf8')) as { materials?: GlbMaterial[] }
  return json.materials ?? []
}

async function exportGlb(page: Page): Promise<Buffer> {
  await clickMenu(page, 'File', /^Export…$/)
  const dialog = page.getByRole('dialog', { name: 'Export' })
  await expect(dialog).toBeVisible()
  await expect(dialog.locator('#export-format-select')).toHaveValue('glb')
  const download = page.waitForEvent('download')
  await dialog.getByRole('button', { name: 'Export', exact: true }).click()
  const file = await download
  expect(file.suggestedFilename()).toMatch(/\.glb$/)
  return readFileSync(await file.path())
}

test('line 22: GLB export writes Mirror and Glass as reflective and BLEND, the translucent plain as BLEND, the opaque plain unchanged', async ({ page }, info) => {
  const mirror = await addColor(page, 'Export mirror', [220, 220, 220])
  await api(page, 'hew.material.set_pbr', { material: mirror, metallic: 1, roughness: 0 })
  const glass = await addColor(page, 'Export glass', [40, 40, 40])
  await api(page, 'hew.material.set_opacity', { material: glass, alpha: 64 })
  await api(page, 'hew.material.set_pbr', { material: glass, metallic: 0, roughness: 0 })
  const opaque = await addColor(page, 'Export opaque', [120, 60, 30])
  const translucent = await addColor(page, 'Export translucent', [30, 120, 60])
  await api(page, 'hew.material.set_opacity', { material: translucent, alpha: 128 })

  for (const [i, m] of [mirror, glass, opaque, translucent].entries()) {
    const box = await boxAt(page, [i * 3, 0], [i * 3 + 2, 2], 1)
    await paint(page, box, m)
  }

  const mats = glbMaterials(await exportGlb(page))
  const find = (pred: (m: GlbMaterial) => boolean) => mats.filter(pred)
  const pbr = (m: GlbMaterial) => m.pbrMetallicRoughness ?? {}

  const mirrorOut = find((m) => pbr(m).metallicFactor === 1 && pbr(m).roughnessFactor === 0)
  expect(mirrorOut.length, 'a Mirror material with metallic 1, roughness 0').toBeGreaterThanOrEqual(1)
  const glassOut = find((m) => m.alphaMode === 'BLEND' && Math.abs((pbr(m).baseColorFactor?.[3] ?? 1) - 64 / 255) < 0.01)
  expect(glassOut.length, 'a Glass material at alpha 64, BLEND').toBeGreaterThanOrEqual(1)
  const translucentOut = find((m) => m.alphaMode === 'BLEND' && Math.abs((pbr(m).baseColorFactor?.[3] ?? 1) - 128 / 255) < 0.01)
  expect(translucentOut.length, 'a translucent plain material at alpha 128, BLEND').toBeGreaterThanOrEqual(1)
  const opaqueOut = find((m) => m.alphaMode === undefined && pbr(m).metallicFactor === 0 && pbr(m).roughnessFactor === 0.8)
  expect(opaqueOut.length, 'an opaque plain material keeps 0.0 and 0.8 and no alphaMode').toBeGreaterThanOrEqual(1)

  await expectNoRefusalToast(page, info)
})

test('line 22 (import): a GLB written by export imports with its factors: Mirror and Glass stay reflective and distinct, the plain ones stay plain', async ({ page }, info) => {
  test.setTimeout(120_000)
  const mirror = await addColor(page, 'Round mirror', [220, 220, 220])
  await api(page, 'hew.material.set_pbr', { material: mirror, metallic: 1, roughness: 0 })
  const glass = await addColor(page, 'Round glass', [40, 40, 40])
  await api(page, 'hew.material.set_opacity', { material: glass, alpha: 64 })
  await api(page, 'hew.material.set_pbr', { material: glass, metallic: 0, roughness: 0 })
  const opaque = await addColor(page, 'Round opaque', [120, 60, 30])
  for (const [i, m] of [mirror, glass, opaque].entries()) {
    const box = await boxAt(page, [i * 3, 0], [i * 3 + 2, 2], 1)
    await paint(page, box, m)
  }
  const original = await exportGlb(page)

  // Import into an empty document: File > New first, then File > Import.
  await clickMenu(page, 'File', /^New$/)
  // The scratch document has unsaved changes: discard them, a real click.
  const discard = page.getByRole('button', { name: /^Don.t Save$/ })
  if (await discard.isVisible({ timeout: 3_000 }).catch(() => false)) await discard.click()
  await page.waitForFunction(() => window.__hew_test?.isReady() === true, null, { timeout: 15_000 })
  const chooser = page.waitForEvent('filechooser')
  await clickMenu(page, 'File', /^Import…$/)
  await (await chooser).setFiles({ name: 'roundtrip.glb', mimeType: 'model/gltf-binary', buffer: original })
  // The app reports the import in a modal; read it, then dismiss it.
  await expect(page.getByText(/^Imported 3 objects\./)).toBeVisible()
  await page.getByRole('button', { name: 'OK', exact: true }).click()

  const factors = (mats: GlbMaterial[]) =>
    mats
      .map((m) => `${m.pbrMetallicRoughness?.metallicFactor ?? 1}/${m.pbrMetallicRoughness?.roughnessFactor ?? 1}`)
      .sort()
  const reimported = glbMaterials(await exportGlb(page))
  // The import reads the two factors. The per-material alphaMode is not read (D28), so the
  // translucent-plain case is not in this import and is not asserted here.
  expect(factors(reimported), 'metallic/roughness pairs after the round trip').toEqual(factors(glbMaterials(original)))

  await expectNoRefusalToast(page, info)
})
