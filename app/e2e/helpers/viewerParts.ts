/**
 * Shared driving for the model viewer's acceptance specs
 * (docs/design/model-viewer.md section 8, W12): the fixture
 * `fixtures/viewer-parts.hew`, its library item "Peg", the viewer's camera
 * read back from `data-camera`, and the projection that turns a world point
 * into a pixel of the viewer, so a spec clicks a part with a real mouse.
 *
 * The fixture's placed geometry is written out here as world points. The
 * component instance's pose is row-major 3 x 4 (`[r00 r01 r02 tx, r10 …]`),
 * as the harness reports it; `placed` applies it.
 */
import { readFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'
import { expect, type Locator, type Page } from '@playwright/test'

declare global {
  interface Window {
    __hew_test?: import('../../src/test/harness').HewTestHarness
  }
}

export type Vec3 = [number, number, number]

export const PARTS_FILE = fileURLToPath(new URL('../fixtures/viewer-parts.hew', import.meta.url))
/** The fixture as the number array the harness takes. */
export const PARTS_BYTES: number[] = Array.from(readFileSync(PARTS_FILE))

/** The library item the fixture is saved as. */
export const PEG = 'Peg'

/** Object ids of the fixture's top-level objects (decimal, as the harness reports). */
export const IDS = {
  shelfBoard: '4294967297',
  unnamedCube: '4294967298',
  tagHidden: '4294967299',
  eyeHidden: '4294967300',
  drawerFront: '4294967301',
  drawerSide: '4294967302',
  /** Leaves of the "Cabinet" definition. */
  cabinetBack: '4294967303',
  cabinetShelf: '4294967304',
  /** The "Peg" component's part: placed twice inside "Cabinet". */
  peg: '4294967305',
} as const

export const CABINET_INSTANCE = '4294967299'
/** The "Cabinet" definition. */
export const CABINET_ID = '4294967298'

/** The viewer's root element. */
export function viewerRoot(page: Page): Locator {
  return page.locator('[data-hew-viewer-root]')
}

/** Opens the app and waits for the test harness. */
export async function openApp(page: Page): Promise<void> {
  await page.goto('/')
  await page.waitForFunction(() => window.__hew_test?.isReady() === true, null, { timeout: 15_000 })
}

/** Loads the fixture into the document and saves it as the Library item "Peg" (File ▸ Save to Library…). */
export async function seedPeg(page: Page): Promise<void> {
  await page.evaluate((bytes) => window.__hew_test!.load(bytes), PARTS_BYTES)
  await page.getByTestId('menu-bar').getByRole('button', { name: 'File', exact: true }).click()
  await page.getByTestId('menu-bar').getByText('Save to Library…', { exact: true }).first().click()
  const prompt = page.getByRole('dialog', { name: 'Save to Library' })
  await prompt.getByRole('textbox').fill(PEG)
  await prompt.getByRole('button', { name: 'Save', exact: true }).click()
  await expect(prompt).not.toBeVisible()
}

/** Opens the Library on its Models category; the Library opens on Components. */
export async function openLibraryCategory(page: Page, category: RegExp): Promise<void> {
  await page.keyboard.press('Shift+L')
  const dialog = page.getByRole('dialog', { name: 'Library' })
  await expect(dialog).toBeVisible()
  await dialog.getByRole('tab', { name: category }).click()
}

/** The Library tile for an item, by its visible name. */
export function libraryTile(page: Page, name: string): Locator {
  return page.locator('[data-filename]').filter({ hasText: name }).first()
}

/** Opens the Library's Models, selects "Peg", and presses "View in 3D". Resolves when the viewer is ready. */
export async function openPegInViewer(page: Page): Promise<Locator> {
  await openLibraryCategory(page, /^Models/)
  const tile = libraryTile(page, PEG)
  await expect(tile).toBeVisible({ timeout: 10_000 })
  await tile.click()
  await page.getByRole('button', { name: 'View in 3D' }).click()
  const root = viewerRoot(page)
  await expect(root).toHaveAttribute('data-state', 'ready', { timeout: 20_000 })
  return root
}

export interface Camera {
  projection: string
  eye: number[]
  target: number[]
  up: number[]
  fov: number
  zoom: number
  width: number
  height: number
}

export async function readCamera(root: Locator): Promise<Camera> {
  const json = await root.getAttribute('data-camera')
  if (json === null) throw new Error('the viewer has no data-camera')
  return JSON.parse(json) as Camera
}

/**
 * Waits until the camera stops changing: the same `data-camera` on 30
 * consecutive animation frames. Orbit damping keeps the camera moving until
 * it settles, so this is the condition, not a timer.
 */
export async function settleCamera(page: Page, root: Locator = viewerRoot(page)): Promise<void> {
  const handle = await root.elementHandle()
  if (handle === null) throw new Error('no viewer to settle')
  await page.evaluate(() => {
    delete (window as unknown as { __settle?: unknown }).__settle
  })
  await page.waitForFunction(
    (el) => {
      const w = window as unknown as { __settle?: { value: string | null; frames: number } }
      const value = el.getAttribute('data-camera')
      if (w.__settle === undefined || w.__settle.value !== value) {
        w.__settle = { value, frames: 0 }
        return false
      }
      w.__settle.frames += 1
      return w.__settle.frames >= 30
    },
    handle,
    { polling: 'raf', timeout: 20_000 },
  )
  await handle.dispose()
}

const sub = (a: number[], b: number[]): number[] => [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
const dot = (a: number[], b: number[]): number => a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
const cross = (a: number[], b: number[]): number[] => [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
const norm = (a: number[]): number[] => {
  const l = Math.hypot(a[0], a[1], a[2])
  return [a[0] / l, a[1] / l, a[2] / l]
}

/** The pixel, relative to the viewer's top-left, where a world point lands. */
export function projectPx(cam: Camera, p: Vec3): { x: number; y: number; depth: number } {
  const f = norm(sub(cam.target, cam.eye))
  const s = norm(cross(f, cam.up))
  const u = cross(s, f)
  const v = sub(p, cam.eye)
  const depth = dot(v, f)
  const t = Math.tan(((cam.fov / cam.zoom) * Math.PI) / 360)
  const nx = dot(v, s) / depth / (t * (cam.width / cam.height))
  const ny = dot(v, u) / depth / t
  return { x: ((nx + 1) / 2) * cam.width, y: ((1 - ny) / 2) * cam.height, depth }
}

/** A point in an instance's frame, placed by its row-major 3 x 4 pose. */
export function placed(pose: number[], p: Vec3): Vec3 {
  return [
    pose[0] * p[0] + pose[1] * p[1] + pose[2] * p[2] + pose[3],
    pose[4] * p[0] + pose[5] * p[1] + pose[6] * p[2] + pose[7],
    pose[8] * p[0] + pose[9] * p[1] + pose[10] * p[2] + pose[11],
  ]
}

/** The centre of an axis-aligned box given as [minX, minY, minZ, maxX, maxY, maxZ]. */
export function centre(b: number[]): Vec3 {
  return [(b[0] + b[3]) / 2, (b[1] + b[4]) / 2, (b[2] + b[5]) / 2]
}

/** The viewer pixel of a world point, in page coordinates. */
export async function pagePoint(root: Locator, p: Vec3): Promise<{ x: number; y: number }> {
  const cam = await readCamera(root)
  const q = projectPx(cam, p)
  if (q.depth <= 0) throw new Error(`world point ${p.join(', ')} is behind the viewer camera`)
  const box = await root.boundingBox()
  if (box === null) throw new Error('the viewer is not on screen')
  return { x: box.x + q.x, y: box.y + q.y }
}

/** A real click (or double-click) on the viewer's pixel for a world point. */
export async function clickWorld(page: Page, root: Locator, p: Vec3, opts: { double?: boolean } = {}): Promise<void> {
  const { x, y } = await pagePoint(root, p)
  await page.mouse.move(x, y, { steps: 2 })
  if (opts.double === true) await page.mouse.dblclick(x, y)
  else await page.mouse.click(x, y)
}

/**
 * The viewer's pixels as the screenshot holds them, counted as "ink" when
 * they differ from the background sampled at the lower left corner. Used to
 * see that a model is drawn and how much of it is opaque.
 */
export async function inkCount(page: Page, root: Locator): Promise<number> {
  await settleCamera(page, root)
  const png = await root.screenshot()
  return page.evaluate(async (b64) => {
    const bytes = Uint8Array.from(atob(b64), (c) => c.charCodeAt(0))
    const bitmap = await createImageBitmap(new Blob([bytes], { type: 'image/png' }))
    const canvas = document.createElement('canvas')
    canvas.width = bitmap.width
    canvas.height = bitmap.height
    const ctx = canvas.getContext('2d')!
    ctx.drawImage(bitmap, 0, 0)
    const data = ctx.getImageData(0, 0, canvas.width, canvas.height).data
    const at = (x: number, y: number) => {
      const i = (y * canvas.width + x) * 4
      return [data[i], data[i + 1], data[i + 2]]
    }
    const bg = at(4, canvas.height - 4)
    let ink = 0
    for (let y = 0; y < canvas.height; y++) {
      for (let x = 0; x < canvas.width; x++) {
        const [r, g, b] = at(x, y)
        if (Math.abs(r - bg[0]) + Math.abs(g - bg[1]) + Math.abs(b - bg[2]) > 40) ink++
      }
    }
    return ink
  }, png.toString('base64'))
}

/** The text the Object Info "Size" row shows for the selected part in the main view. */
export async function objectInfoSize(page: Page): Promise<string> {
  const text = await page.getByTestId('measure-size').textContent()
  if (text === null) throw new Error('no Size row')
  return text.replace(/\s+/g, ' ').trim()
}

/** The main view's camera, as the harness reports it. */
export async function mainCamera(page: Page): Promise<unknown> {
  return page.evaluate(() => window.__hew_test!.getCameraState())
}

/**
 * The colours of the viewer's pixels at world points, read from a screenshot
 * of the viewer. Each point is projected with the viewer's camera.
 */
export async function samplePixels(page: Page, root: Locator, points: Vec3[]): Promise<[number, number, number][]> {
  await settleCamera(page, root)
  const cam = await readCamera(root)
  const png = await root.screenshot()
  const pixels = points.map((p) => projectPx(cam, p))
  return page.evaluate(
    async ([b64, pts]) => {
      const bytes = Uint8Array.from(atob(b64), (c) => c.charCodeAt(0))
      const bitmap = await createImageBitmap(new Blob([bytes], { type: 'image/png' }))
      const canvas = document.createElement('canvas')
      canvas.width = bitmap.width
      canvas.height = bitmap.height
      const ctx = canvas.getContext('2d')!
      ctx.drawImage(bitmap, 0, 0)
      return pts.map(([x, y]) => {
        const d = ctx.getImageData(Math.round(x), Math.round(y), 1, 1).data
        return [d[0], d[1], d[2]] as [number, number, number]
      })
    },
    [png.toString('base64'), pixels.map((q) => [q.x, q.y])] as [string, number[][]],
  )
}

/** The background colour of the viewer, sampled at its lower left corner. */
export async function backgroundPixel(page: Page, root: Locator): Promise<[number, number, number]> {
  const box = await root.boundingBox()
  if (box === null) throw new Error('no viewer box')
  const png = await root.screenshot()
  return page.evaluate(
    async ([b64, y]) => {
      const bytes = Uint8Array.from(atob(b64), (c) => c.charCodeAt(0))
      const bitmap = await createImageBitmap(new Blob([bytes], { type: 'image/png' }))
      const canvas = document.createElement('canvas')
      canvas.width = bitmap.width
      canvas.height = bitmap.height
      const ctx = canvas.getContext('2d')!
      ctx.drawImage(bitmap, 0, 0)
      const d = ctx.getImageData(4, y, 1, 1).data
      return [d[0], d[1], d[2]] as [number, number, number]
    },
    [png.toString('base64'), Math.round(box.height) - 4] as [string, number],
  )
}

/** The 8 corners of an axis-aligned box given as [minX, minY, minZ, maxX, maxY, maxZ]. */
export function corners(b: number[]): Vec3[] {
  const out: Vec3[] = []
  for (const x of [b[0], b[3]]) for (const y of [b[1], b[4]]) for (const z of [b[2], b[5]]) out.push([x, y, z])
  return out
}

/** The convex hull of 2D points (monotone chain), counter-clockwise. */
function hull2d(points: [number, number][]): [number, number][] {
  const pts = [...points].sort((a, b) => a[0] - b[0] || a[1] - b[1])
  const cross = (o: [number, number], a: [number, number], b: [number, number]) =>
    (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
  const lower: [number, number][] = []
  for (const p of pts) {
    while (lower.length >= 2 && cross(lower[lower.length - 2], lower[lower.length - 1], p) <= 0) lower.pop()
    lower.push(p)
  }
  const upper: [number, number][] = []
  for (const p of [...pts].reverse()) {
    while (upper.length >= 2 && cross(upper[upper.length - 2], upper[upper.length - 1], p) <= 0) upper.pop()
    upper.push(p)
  }
  return [...lower.slice(0, -1), ...upper.slice(0, -1)]
}

/**
 * Evenly spaced viewer pixels inside the projected convex hull of a set of
 * world points, the screen area a solid covers from its corners, and outside
 * the hull of `without` when given (what another solid in front would cover).
 */
export async function hullPixels(
  page: Page,
  root: Locator,
  world: Vec3[],
  n: number,
  without: Vec3[] = [],
): Promise<[number, number][]> {
  await settleCamera(page, root)
  const cam = await readCamera(root)
  const project = (points: Vec3[]) =>
    hull2d(
      points.map((p) => {
        const q = projectPx(cam, p)
        return [q.x, q.y] as [number, number]
      }),
    )
  const hull = project(world)
  const holes = without.length > 0 ? project(without) : null
  const inside = (poly: [number, number][], x: number, y: number): boolean => {
    for (let i = 0; i < poly.length; i++) {
      const a = poly[i]
      const b = poly[(i + 1) % poly.length]
      if ((b[0] - a[0]) * (y - a[1]) - (b[1] - a[1]) * (x - a[0]) < 0) return false
    }
    return true
  }
  const xs = hull.map((p) => p[0])
  const ys = hull.map((p) => p[1])
  const out: [number, number][] = []
  for (let i = 0; i < n; i++) {
    for (let j = 0; j < n; j++) {
      const x = Math.min(...xs) + ((Math.max(...xs) - Math.min(...xs)) * (i + 0.5)) / n
      const y = Math.min(...ys) + ((Math.max(...ys) - Math.min(...ys)) * (j + 0.5)) / n
      if (inside(hull, x, y) && (holes === null || !inside(holes, x, y))) out.push([x, y])
    }
  }
  return out
}

/** The colours of the viewer's pixels at viewer coordinates, from a screenshot. */
export async function samplePx(page: Page, root: Locator, pts: [number, number][]): Promise<[number, number, number][]> {
  await settleCamera(page, root)
  return samplePixelsAt(page, root, pts)
}

/** The colours at viewer coordinates of any element's screenshot (no camera to wait for). */
export async function samplePixelsAt(page: Page, root: Locator, pts: [number, number][]): Promise<[number, number, number][]> {
  const png = await root.screenshot()
  return page.evaluate(
    async ([b64, list]) => {
      const bytes = Uint8Array.from(atob(b64), (c) => c.charCodeAt(0))
      const bitmap = await createImageBitmap(new Blob([bytes], { type: 'image/png' }))
      const canvas = document.createElement('canvas')
      canvas.width = bitmap.width
      canvas.height = bitmap.height
      const ctx = canvas.getContext('2d')!
      ctx.drawImage(bitmap, 0, 0)
      return list.map(([x, y]) => {
        const d = ctx.getImageData(Math.floor(x), Math.floor(y), 1, 1).data
        return [d[0], d[1], d[2]] as [number, number, number]
      })
    },
    [png.toString('base64'), pts] as [string, [number, number][]],
  )
}
