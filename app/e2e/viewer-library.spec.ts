import { test, expect, type Locator, type Page } from '@playwright/test'
import { requiresPreview } from './helpers/preview'
import { raiseFormatVersion } from './helpers/raiseFormatVersion'
import { settleFrame } from './helpers/render'
import {
  backgroundPixel,
  corners,
  hullPixels,
  samplePx,
  type Vec3,
  CABINET_INSTANCE,
  IDS,
  PEG,
  PARTS_BYTES,
  centre,
  clickWorld,
  inkCount,
  libraryTile,
  mainCamera,
  objectInfoSize,
  openApp,
  openLibraryCategory,
  openPegInViewer,
  placed,
  projectPx,
  readCamera,
  samplePixelsAt,
  seedPeg,
  settleCamera,
  viewerRoot,
} from './helpers/viewerParts'

/**
 * The model viewer in the Library (docs/design/model-viewer.md section 8,
 * the automated lines marked W12, web build). Every step is a real mouse,
 * wheel or keyboard event on the viewer's pixels, or a click in the Library
 * and the main view. A world point is turned into a pixel with the camera
 * the viewer publishes in `data-camera`.
 *
 * Each test seeds its own library: the fixture saved as "Peg".
 */

test.skip(({ browserName }) => browserName !== 'chromium', 'the viewer checks read pixels as SwiftShader draws them, and a launch flag is Chromium-only')

test.beforeEach(async ({ page }) => {
  await openApp(page)
  await seedPeg(page)
})

/**
 * Empties the document, draws one plate and (for 'tag' and 'hidden') hides it, then saves the
 * document as a Library model named `name`.
 */
async function saveOnePlate(page: Page, name: string, mode: 'plain' | 'tag' | 'hidden'): Promise<void> {
  await emptyDocument(page)
  await page.evaluate((m) => {
    const h = window.__hew_test!
    const plate = h.drawBox([1, 0, 0], [1.18, 0.18, 0], 0.01)
    if (m === 'tag') h.addNodeTag('object', plate, ['Hardware'])
    if (m === 'hidden') h.toggleNodeHidden({ kind: 'object', id: plate })
  }, mode)
  await saveDocumentAs(page, name)
}

/** File ▸ Save to Library…: the whole document, saved as a model named `name`. */
async function saveDocumentAs(page: Page, name: string): Promise<void> {
  await page.getByTestId('menu-bar').getByRole('button', { name: 'File', exact: true }).click()
  await page.getByTestId('menu-bar').getByText('Save to Library…', { exact: true }).first().click()
  const prompt = page.getByRole('dialog', { name: 'Save to Library' })
  await prompt.getByRole('textbox').fill(name)
  await prompt.getByRole('button', { name: 'Save', exact: true }).click()
  await expect(prompt).not.toBeVisible()
}

/** Removes every object and the cabinet instance from the document. */
async function emptyDocument(page: Page): Promise<void> {
  await page.evaluate((cabinet) => {
    const h = window.__hew_test!
    for (const id of h.getObjectIds()) h.deleteObject(id)
    // Deleting the cabinet's parts may already have taken the instance with them.
    if (h.getInstanceDef(cabinet) !== null) h.deleteNode('instance', cabinet)
  }, CABINET_INSTANCE)
}

/** Opens a Library model in the viewer and returns the viewer root once it has settled (ready or empty). */
async function openItemInViewer(page: Page, name: string): Promise<Locator> {
  await openLibraryCategory(page, /^Models/)
  const tile = libraryTile(page, name)
  await expect(tile).toBeVisible({ timeout: 10_000 })
  await tile.click()
  await page.getByRole('button', { name: 'View in 3D' }).click()
  const root = viewerRoot(page)
  await expect(root).toHaveAttribute('data-state', /^(ready|empty)$/, { timeout: 20_000 })
  return root
}

/**
 * Two main-view cameras as the harness reports them, equal up to floating-point noise
 * (the same pose read back after a round trip differs in the 15th digit).
 */
function expectSameCamera(after: unknown, before: unknown): void {
  const a = after as Record<string, unknown>
  const b = before as Record<string, unknown>
  expect(Object.keys(a).sort()).toEqual(Object.keys(b).sort())
  for (const key of Object.keys(b)) {
    const x = a[key]
    const y = b[key]
    if (Array.isArray(y)) {
      expect(x).toHaveLength(y.length)
      ;(x as number[]).forEach((v, i) => expect(v).toBeCloseTo((y as number[])[i], 9))
    } else if (typeof y === 'number') {
      expect(x as number).toBeCloseTo(y, 9)
    } else {
      expect(x).toEqual(y)
    }
  }
}

/** Euclidean distance between two RGB colours. */
function distance(a: [number, number, number], b: [number, number, number]): number {
  return Math.hypot(a[0] - b[0], a[1] - b[1], a[2] - b[2])
}

/** Points on the faces the x-ray test weighs: the cube, the shelf board and a drawer front. */
async function faceSpots(page: Page, root: Locator): Promise<[number, number][]> {
  const out: [number, number][] = []
  for (const id of [IDS.unnamedCube, IDS.drawerFront]) {
    const b = await page.evaluate((i) => window.__hew_test!.getObjectBounds(i), id)
    out.push(...(await hullPixels(page, root, corners(b), 12)))
  }
  return out
}

/** The three lengths of a size text, as numbers, largest first. */
function sortedLengths(text: string): number[] {
  return (text.match(/-?\d+(\.\d+)?/g) ?? []).map(Number).sort((a, b) => b - a)
}

/** The Back control inside the viewer, when it shows (the viewer is inside a group or component). */
const back = (root: Locator): Locator => root.locator('.hewv-back')

/** Reads the viewer's card: its name and size text. */
async function card(root: Locator): Promise<{ name: string; size: string }> {
  const name = (await root.locator('.hewv-name').textContent()) ?? ''
  const size = (await root.locator('.hewv-size').textContent()) ?? ''
  return { name: name.trim(), size: size.trim() }
}

test('View in 3D: the model is drawn, a drag changes the camera, the wheel changes the zoom', async ({ page }) => {
  const root = await openPegInViewer(page)
  // The Library's viewer draws no link to the project (the embed does, D43).
  await expect(root.locator('a.hewv-link')).toHaveCount(0)
  expect(await inkCount(page, root)).toBeGreaterThan(500)

  await settleCamera(page)
  const before = await readCamera(root)
  const box = await root.boundingBox()
  if (box === null) throw new Error('no viewer box')
  const cx = box.x + box.width / 2
  const cy = box.y + box.height / 2
  await page.mouse.move(cx, cy)
  await page.mouse.down()
  await page.mouse.move(cx + 140, cy + 50, { steps: 14 })
  await page.mouse.up()
  await settleCamera(page)
  const afterDrag = await readCamera(root)
  expect(afterDrag.eye).not.toEqual(before.eye)

  const distance = (c: { eye: number[]; target: number[] }) => Math.hypot(...c.eye.map((v, i) => v - c.target[i]))
  const beforeWheel = distance(afterDrag)
  await page.mouse.move(cx, cy)
  await page.mouse.wheel(0, -600)
  await settleCamera(page)
  const afterWheel = distance(await readCamera(root))
  expect(Math.abs(afterWheel - beforeWheel)).toBeGreaterThan(0.01)
})

test('X-ray: the button reads pressed and face opacity drops; toggling back restores it', async ({ page }) => {
  const root = await openPegInViewer(page)
  const xray = root.getByRole('button', { name: 'X-ray' })
  const faces = await faceSpots(page, root)
  const background = await backgroundPixel(page, root)
  // The median distance from the background: a face that shows through is near the background,
  // and the back edges that x-ray adds are too few to move it.
  const weight = async () => {
    const pixels = await samplePx(page, root, faces)
    const dists = pixels.map((c) => distance(c, background)).sort((a, b) => a - b)
    return dists[Math.floor(dists.length / 2)]
  }
  await expect(xray).toHaveAttribute('aria-pressed', 'false')
  const shaded = await weight()

  await xray.click()
  await expect(xray).toHaveAttribute('aria-pressed', 'true')
  await expect(root).toHaveAttribute('data-render-mode', 'xray')
  const translucent = await weight()
  expect(translucent).toBeLessThan(shaded * 0.7)

  await xray.click()
  await expect(xray).toHaveAttribute('aria-pressed', 'false')
  await expect(root).toHaveAttribute('data-render-mode', 'shaded')
  expect(await weight()).toBeGreaterThan(translucent * 2)
})

test('a click on the rotated board shows its name and three lengths equal to Object Info Size', async ({ page }) => {
  const root = await openPegInViewer(page)
  const board = await page.evaluate((id) => window.__hew_test!.getObjectBounds(id), IDS.shelfBoard)
  await clickWorld(page, root, centre(board))
  await expect(root.locator('.hewv-name')).toHaveText('Shelf Board')
  const shown = await card(root)
  expect(sortedLengths(shown.size)).toHaveLength(3)

  // Close the viewer and the Library, then read the same part's Size in the main view.
  await page.keyboard.press('Escape')
  await page.keyboard.press('Escape')
  await expect(page.getByRole('dialog', { name: 'Library' })).not.toBeVisible()
  await page.getByText('Shelf Board', { exact: true }).first().click()
  const info = await objectInfoSize(page)
  expect(sortedLengths(shown.size)).toEqual(sortedLengths(info))
  expect(shown.size).toBe(info)
})

test('Select All with the viewer focused and a part selected does not select the card text', async ({ page }) => {
  const root = await openPegInViewer(page)
  const board = await page.evaluate((id) => window.__hew_test!.getObjectBounds(id), IDS.shelfBoard)
  await clickWorld(page, root, centre(board))
  await expect(root.locator('.hewv-name')).toHaveText('Shelf Board')
  const shown = await card(root)
  await root.focus()
  await page.keyboard.press(process.platform === 'darwin' ? 'Meta+a' : 'Control+a')
  const selected = await page.evaluate(() => window.getSelection()?.toString() ?? '')
  expect(selected).not.toContain(shown.name)
  expect(selected).not.toContain(shown.size)
})

test('a click on the unnamed solid reads "Object 2", as the outliner does', async ({ page }) => {
  const root = await openPegInViewer(page)
  const cube = await page.evaluate((id) => window.__hew_test!.getObjectBounds(id), IDS.unnamedCube)
  await clickWorld(page, root, centre(cube))
  await expect(root.locator('.hewv-name')).toHaveText('Object 2')

  await page.keyboard.press('Escape')
  await page.keyboard.press('Escape')
  await expect(page.getByRole('dialog', { name: 'Library' })).not.toBeVisible()
  await expect(page.getByText('Object 2', { exact: true }).first()).toBeVisible()
})

test('double-click the group names it; a child shows its name and size; Escape leaves', async ({ page }) => {
  const root = await openPegInViewer(page)
  const front = await page.evaluate((id) => window.__hew_test!.getObjectBounds(id), IDS.drawerFront)
  await clickWorld(page, root, centre(front), { double: true })
  await expect(root).toHaveAttribute('data-context', /./)
  await expect(back(root)).toContainText('Back')
  await expect(back(root)).toContainText('Drawer')

  await clickWorld(page, root, centre(front))
  await expect(root.locator('.hewv-name')).toHaveText('Drawer Front')
  expect(sortedLengths((await card(root)).size)).toEqual([0.4, 0.12, 0.018])

  await page.keyboard.press('Escape')
  await expect(root).not.toHaveAttribute('data-context', /./)
  await expect(back(root)).toBeHidden()
})

test('component: double-click names it; the named part shows its scaled size; the twice-used part reads "Object" and lights both copies; double-click changes nothing', async ({ page }) => {
  const root = await openPegInViewer(page)
  const pose = await page.evaluate((i) => window.__hew_test!.getInstancePose(i), CABINET_INSTANCE)
  if (pose === null) throw new Error('no cabinet pose')
  const cabinetBack = await page.evaluate((id) => window.__hew_test!.getObjectBounds(id), IDS.cabinetBack)
  const backWorld = placed(pose, centre(cabinetBack))

  await clickWorld(page, root, backWorld, { double: true })
  await expect(back(root)).toContainText('Left Cabinet (Cabinet)')

  await clickWorld(page, root, backWorld)
  await expect(root.locator('.hewv-name')).toHaveText('Cabinet Back')
  expect(sortedLengths((await card(root)).size)).toEqual([0.8, 0.375, 0.03])

  // The peg component's instances inside the cabinet, each placed in the cabinet's frame.
  const pegComponent = await page.evaluate(() => {
    const h = window.__hew_test!
    return h.getComponentIds().find((c) => h.getComponentName(c) === 'Peg') ?? null
  })
  if (pegComponent === null) throw new Error('no Peg component')
  const pegInstances = await page.evaluate((c) => window.__hew_test!.getInstancesOf(c), pegComponent)
  expect(pegInstances).toHaveLength(2)
  const pegLocal = centre(await page.evaluate((id) => window.__hew_test!.getObjectBounds(id), IDS.peg))
  const copies: [number, number, number][] = []
  for (const inst of pegInstances) {
    const instPose = await page.evaluate((i) => window.__hew_test!.getInstancePose(i), inst)
    if (instPose === null) throw new Error('no peg pose')
    copies.push(placed(pose, placed(instPose, pegLocal)))
  }

  // The peg is the one part of the cabinet that is not named. A highlighted part is drawn orange: before
  // the click, no pixel near either copy is orange, and the unrelated cube has none; after it, both copies
  // have orange pixels around them and the cube still has none.
  const cubeCentre = centre(await page.evaluate((id) => window.__hew_test!.getObjectBounds(id), IDS.unnamedCube))
  const orangeAround = async (world: Vec3): Promise<number> => {
    const q = projectPx(await readCamera(root), world)
    const pts: [number, number][] = []
    for (let dx = -3; dx <= 3; dx++) for (let dy = -3; dy <= 3; dy++) pts.push([q.x + dx, q.y + dy])
    const colours = await samplePx(page, root, pts)
    return colours.filter((c) => c[0] - c[2] > 50).length
  }
  const before = [await orangeAround(copies[0]), await orangeAround(copies[1]), await orangeAround(cubeCentre)]
  expect(before).toEqual([0, 0, 0])
  await clickWorld(page, root, copies[0])
  await expect(root.locator('.hewv-name')).toHaveText('Object')
  await expect(root).toHaveAttribute('data-selection', /^member:/)
  const after = [await orangeAround(copies[0]), await orangeAround(copies[1]), await orangeAround(cubeCentre)]
  expect(after[0]).toBeGreaterThan(0)
  expect(after[1]).toBeGreaterThan(0)
  expect(after[2]).toBe(0)

  // The double-click on a member changes neither the context nor the selection.
  const contextBefore = await root.getAttribute('data-context')
  const selectionBefore = await root.getAttribute('data-selection')
  await clickWorld(page, root, copies[1], { double: true })
  await expect(root).toHaveAttribute('data-selection', selectionBefore ?? /./)
  expect(await root.getAttribute('data-context')).toBe(contextBefore)
  expect(await root.getAttribute('data-selection')).toBe(selectionBefore)
  await expect(root.locator('.hewv-name')).toHaveText('Object')
})

test('Escape at the top closes the viewer; the Library stays open with focus on "View in 3D"', async ({ page }) => {
  const root = await openPegInViewer(page)
  await expect(root).toBeVisible()
  await page.keyboard.press('Escape')
  await expect(root).toHaveCount(0)
  await expect(page.getByRole('dialog', { name: 'Library' })).toBeVisible()
  await expect(page.getByRole('button', { name: 'View in 3D' })).toBeFocused()
})

test('a part under a hidden tag, or hidden by the user, is not drawn; a click where it sits selects nothing of its own', async ({ page }) => {
  const root = await openPegInViewer(page)
  const background = await backgroundPixel(page, root)
  // The eye-hidden plate, in the fixture: none of its projected area is ink.
  const eyeBox = await page.evaluate((i) => window.__hew_test!.getObjectBounds(i), IDS.eyeHidden)
  const eyePts = await hullPixels(page, root, corners(eyeBox), 40)
  const eyeColours = await samplePx(page, root, eyePts)
  const inked = eyeColours.filter((c) => distance(c, background) > 40).length
  expect(inked / eyeColours.length).toBeLessThan(0.05)

  // Clicks where the two hidden plates sit select neither of them.
  for (const id of [IDS.tagHidden, IDS.eyeHidden]) {
    const point = centre(await page.evaluate((i) => window.__hew_test!.getObjectBounds(i), id))
    await clickWorld(page, root, point)
    expect(await root.getAttribute('data-selection')).not.toBe(`object:${id}`)
  }
  await page.keyboard.press('Escape')
  await page.keyboard.press('Escape')

  // The tag plate projects over the cube, so the fixture cannot show it empty. Three one-plate items
  // do: a plate under a hidden tag and one hidden by the user show "Nothing to show"; a plain plate
  // is the control and is drawn.
  await saveOnePlate(page, 'Tagged Plate', 'tag')
  await saveOnePlate(page, 'Plain Plate', 'plain')
  await saveOnePlate(page, 'Hidden Plate', 'hidden')
  for (const [name, expected] of [
    ['Tagged Plate', 'empty'],
    ['Plain Plate', 'ready'],
    ['Hidden Plate', 'empty'],
  ] as const) {
    const plate = await openItemInViewer(page, name)
    await expect(plate).toHaveAttribute('data-state', expected)
    if (expected === 'empty') {
      await expect(plate.getByRole('alert')).toHaveText('Nothing to show')
    } else {
      expect(await inkCount(page, plate)).toBeGreaterThan(200)
    }
    await page.keyboard.press('Escape')
    await expect(plate).toHaveCount(0)
  }
})

test('theme and language: with the viewer open, the background and the viewer strings follow the settings', async ({ page }) => {
  const root = await openPegInViewer(page)
  await expect(root).toHaveAttribute('data-theme', 'light')
  await expect(root.getByRole('button', { name: 'X-ray' })).toBeVisible()

  await page.evaluate(() => {
    localStorage.setItem('hew.settings.theme', 'dark')
    window.dispatchEvent(new StorageEvent('storage', { key: 'hew.settings.theme', newValue: 'dark' }))
  })
  await expect(root).toHaveAttribute('data-theme', 'dark')
  const dark = await backgroundPixel(page, root)
  expect(Math.max(...dark)).toBeLessThan(90)

  await page.evaluate(() => {
    localStorage.setItem('hew.settings.language', 'de')
    window.dispatchEvent(new StorageEvent('storage', { key: 'hew.settings.language', newValue: 'de' }))
  })
  await expect(page.locator('html')).toHaveAttribute('lang', 'de')
  await expect(root.getByRole('button', { name: 'Röntgen' })).toBeVisible()
  await expect(page.getByRole('button', { name: 'Zurück zur Bibliothek' })).toBeVisible()
  await expect(root).toHaveAttribute('aria-label', '3D-Ansicht')
})

test('the dimension is drawn in the app unit; changing the unit with the viewer open changes the card and the dimension text', async ({ page }) => {
  // The viewer's dimension labels are drawn with the 2D canvas; record what it draws.
  await page.evaluate(() => {
    const w = window as unknown as { __texts: string[] }
    w.__texts = []
    const proto = CanvasRenderingContext2D.prototype
    const original = proto.fillText
    proto.fillText = function (this: CanvasRenderingContext2D, text: string, x: number, y: number, maxWidth?: number) {
      w.__texts.push(String(text))
      return original.call(this, text, x, y, maxWidth)
    }
  })
  const drawn = () => page.evaluate(() => (window as unknown as { __texts: string[] }).__texts)
  const root = await openPegInViewer(page)
  await expect.poll(drawn).toContain('0.2 m')

  const cube = centre(await page.evaluate((id) => window.__hew_test!.getObjectBounds(id), IDS.unnamedCube))
  await clickWorld(page, root, cube)
  await expect(root.locator('.hewv-name')).toHaveText('Object 2')
  expect((await card(root)).size).toBe('0.2 m × 0.2 m × 0.2 m')

  await page.evaluate(() => window.__hew_test!.setLengthUnit('mm'))
  await expect(root.locator('.hewv-size')).toHaveText('200 mm × 200 mm × 200 mm')
  await expect.poll(drawn).toContain('200 mm')
})

test('a material item has no "View in 3D" in the pane or the menu', async ({ page }) => {
  // A saved material: a real swatch in the Materials tray, saved from its palette.
  await page.evaluate(() => window.__hew_test!.addMaterial('Oak', 180, 130, 70, 255))
  await page.getByText('Materials', { exact: true }).first().click()
  await page.getByTitle('Oak').click()
  await page.getByRole('button', { name: 'Save to Library', exact: true }).click()
  const prompt = page.getByRole('dialog', { name: 'Save to Library' })
  if (await prompt.isVisible().catch(() => false)) {
    await prompt.getByRole('textbox').fill('Oak')
    await prompt.getByRole('button', { name: 'Save', exact: true }).click()
  }

  await openLibraryCategory(page, /^Materials/)
  const oak = libraryTile(page, 'Oak')
  await expect(oak).toBeVisible({ timeout: 10_000 })
  await oak.click()
  await expect(page.getByRole('button', { name: 'View in 3D' })).toHaveCount(0)
  await oak.getByRole('button', { name: 'Oak actions' }).click({ force: true })
  await expect(page.getByRole('menu', { name: 'Oak actions' })).toBeVisible()
  await expect(page.getByRole('menu', { name: 'Oak actions' }).getByText('View in 3D', { exact: true })).toHaveCount(0)
})

test.describe('profile items', () => {
  requiresPreview('fillet')

  // The built-in profiles have no item menu at all, so the pane is the other place to look.
  test('a profile item has no "View in 3D" in the pane or the menu', async ({ page }) => {
    await openLibraryCategory(page, /^Profiles/)
    const profile = page.locator('[data-filename]').first()
    await expect(profile).toBeVisible({ timeout: 10_000 })
    await profile.click()
    await expect(page.getByRole('dialog', { name: 'Library' }).locator('.hwlib__btn-primary')).toHaveText('Use')
    await expect(page.getByRole('button', { name: 'View in 3D' })).toHaveCount(0)
    await profile.click({ button: 'right' })
    await expect(page.getByRole('menu')).toHaveCount(0)
  })
})

test('the item menu\'s "View in 3D" opens the same viewer as the pane button', async ({ page }) => {
  await openLibraryCategory(page, /^Models/)
  const tile = libraryTile(page, PEG)
  await expect(tile).toBeVisible({ timeout: 10_000 })
  await tile.getByRole('button', { name: `${PEG} actions` }).click()
  await page.getByRole('menu', { name: `${PEG} actions` }).getByText('View in 3D', { exact: true }).click()
  const root = viewerRoot(page)
  await expect(root).toHaveAttribute('data-state', 'ready', { timeout: 20_000 })
  await expect(root.locator('.hewv-card')).toBeHidden()
  expect(await inkCount(page, root)).toBeGreaterThan(500)
})

test('arrow keys and Enter change nothing in the viewer; "Fit" inside a group keeps "Back" visible', async ({ page }) => {
  const root = await openPegInViewer(page)
  await settleCamera(page)
  const before = await readCamera(root)
  for (const key of ['ArrowLeft', 'ArrowLeft', 'ArrowUp', 'ArrowDown', 'ArrowRight', 'Enter']) {
    await page.keyboard.press(key)
  }
  await settleCamera(page)
  expect(await readCamera(root)).toEqual(before)
  await expect(root).toHaveAttribute('data-state', 'ready')
  await expect(root).not.toHaveAttribute('data-selection', /./)
  await expect(root).not.toHaveAttribute('data-context', /./)

  const front = centre(await page.evaluate((id) => window.__hew_test!.getObjectBounds(id), IDS.drawerFront))
  await clickWorld(page, root, front, { double: true })
  await expect(back(root)).toContainText('Drawer')
  await root.getByRole('button', { name: 'Fit' }).click()
  await settleCamera(page)
  await expect(back(root)).toBeVisible()
  await expect(back(root)).toContainText('Drawer')
  await expect(root).toHaveAttribute('data-context', /./)
})

test('orbiting and clicking in the viewer leaves the main view\'s camera and selection, and its recorder, unchanged', async ({ page }) => {
  await page.evaluate((id) => window.__hew_test!.selectObjects([id]), IDS.shelfBoard)
  await page.waitForFunction(() => window.__hew_test!.getSelection().length === 1)
  const cameraBefore = await mainCamera(page)
  const selectionBefore = await page.evaluate(() => window.__hew_test!.getSelection())

  await page.evaluate(() => window.__hew_test!.startRecording())
  const root = await openPegInViewer(page)
  const box = await root.boundingBox()
  if (box === null) throw new Error('no viewer box')
  const cx = box.x + box.width / 2
  const cy = box.y + box.height / 2
  await page.mouse.move(cx, cy)
  await page.mouse.down()
  await page.mouse.move(cx + 120, cy + 40, { steps: 12 })
  await page.mouse.up()
  await settleCamera(page)
  await clickWorld(page, root, centre(await page.evaluate((id) => window.__hew_test!.getObjectBounds(id), IDS.unnamedCube)))
  await page.keyboard.press('Escape')
  await page.keyboard.press('Escape')
  await expect(page.getByRole('dialog', { name: 'Library' })).not.toBeVisible()

  expectSameCamera(await mainCamera(page), cameraBefore)
  expect(await page.evaluate(() => window.__hew_test!.getSelection())).toEqual(selectionBefore)
  const recording = JSON.parse(await page.evaluate(() => {
    window.__hew_test!.stopRecording()
    return window.__hew_test!.takeRecording()
  })) as { calls: { method: string }[]; input: { kind: string }[] }
  // The keys this test pressed itself (to open and close the Library) are recorded; nothing the viewer
  // did with the mouse, the wheel or the keyboard is.
  const notKeys = recording.input.filter((e) => e.kind !== 'keydown' && e.kind !== 'keyup')
  expect(notKeys).toEqual([])
  const keys = recording.input.map((e) => (e as { key?: string }).key)
  expect(keys.every((k) => k === 'Shift' || k === 'L' || k === 'Escape')).toBe(true)
  expect(recording.calls).toHaveLength(0)
})

test('opening and closing the viewer records no Load in the main document', async ({ page }) => {
  await page.evaluate(() => window.__hew_test!.startRecording())
  const root = await openPegInViewer(page)
  await page.keyboard.press('Escape')
  await expect(root).toHaveCount(0)
  await page.keyboard.press('Escape')
  await expect(page.getByRole('dialog', { name: 'Library' })).not.toBeVisible()
  const recording = JSON.parse(await page.evaluate(() => {
    window.__hew_test!.stopRecording()
    return window.__hew_test!.takeRecording()
  })) as { calls: { method: string }[] }
  expect(recording.calls.filter((c) => /^load$/i.test(c.method))).toHaveLength(0)
})

test('a file saved by a newer Hew shows the newer-version text in the Library viewer', async ({ page }) => {
  await openLibraryCategory(page, /^Models/)
  const fileName = await libraryTile(page, PEG).getAttribute('data-filename')
  if (fileName === null) throw new Error('the Peg tile has no file name')
  await page.keyboard.press('Escape')

  // The item's file, rewritten in place with its manifest's format_version raised by one.
  const raised = Array.from(raiseFormatVersion(new Uint8Array(PARTS_BYTES)))
  await page.evaluate(
    async ([name, bytes]) => {
      let dir = await (await navigator.storage.getDirectory()).getDirectoryHandle('library')
      const parts = name.split('/')
      for (const folder of parts.slice(0, -1)) dir = await dir.getDirectoryHandle(folder)
      const file = await dir.getFileHandle(parts[parts.length - 1])
      const writable = await file.createWritable()
      await writable.write(new Uint8Array(bytes))
      await writable.close()
    },
    [fileName, raised] as [string, number[]],
  )
  await page.reload()
  await page.waitForFunction(() => window.__hew_test?.isReady() === true, null, { timeout: 15_000 })

  await openLibraryCategory(page, /^Models/)
  const tile = libraryTile(page, PEG)
  await expect(tile).toBeVisible({ timeout: 10_000 })
  await tile.click()
  await page.getByRole('button', { name: 'View in 3D' }).click()
  const root = viewerRoot(page)
  await expect(root).toHaveAttribute('data-state', 'error', { timeout: 20_000 })
  await expect(root).toHaveAttribute('data-error', 'newer')
  await expect(root.getByRole('alert')).toHaveText(
    'This file needs a newer version of Hew than this one. Update Hew and try again.',
  )
})

test('an item with no geometry shows "Nothing to show", and no X-ray or Fit control', async ({ page }) => {
  await emptyDocument(page)
  await saveDocumentAs(page, 'Empty Model')
  const root = await openItemInViewer(page, 'Empty Model')
  await expect(root).toHaveAttribute('data-state', 'empty')
  await expect(root.getByRole('alert')).toHaveText('Nothing to show')
  await expect(root.getByRole('button', { name: 'X-ray' })).toBeHidden()
  await expect(root.getByRole('button', { name: 'Fit' })).toBeHidden()
})

/**
 * The world ends of the cube edge that projects longest from `camera`, found once so that the same
 * edge is measured every time after.
 */
async function longestCubeEdge(page: Page, project: (p: Vec3) => Promise<[number, number] | null>): Promise<[Vec3, Vec3]> {
  const b = await page.evaluate((i) => window.__hew_test!.getObjectBounds(i), IDS.unnamedCube)
  const c = corners(b)
  let best: { a: Vec3; b: Vec3; length: number } | null = null
  for (let i = 0; i < c.length; i++) {
    for (let j = i + 1; j < c.length; j++) {
      if ([0, 1, 2].filter((k) => c[i][k] === c[j][k]).length !== 2) continue
      const pa = await project(c[i])
      const pb = await project(c[j])
      if (pa === null || pb === null) continue
      const length = Math.hypot(pb[0] - pa[0], pb[1] - pa[1])
      if (best === null || length > best.length) best = { a: c[i], b: c[j], length }
    }
  }
  if (best === null) throw new Error('no cube edge projects into view')
  return [best.a, best.b]
}

/**
 * The width, in pixels, of a drawn edge, averaged over ten profiles across it. Each profile is
 * darkness summed across the line, in pixels of full contrast, so the answer does not depend on how
 * the line falls on the pixel grid; averaging along the edge evens out what is left.
 */
async function lineWidth(
  page: Page,
  surface: Locator,
  ends: [[number, number], [number, number]],
): Promise<number> {
  const [a, b] = ends
  const length = Math.hypot(b[0] - a[0], b[1] - a[1])
  const nx = -(b[1] - a[1]) / length
  const ny = (b[0] - a[0]) / length
  const pts: [number, number][] = []
  const steps = 10
  const reach = 3
  const perStep = 0.25
  const offsets: number[] = []
  for (let t = -reach; t <= reach + 1e-9; t += perStep) offsets.push(t)
  for (let k = 0; k < steps; k++) {
    const f = 0.2 + (0.6 * k) / (steps - 1)
    const cx = a[0] + (b[0] - a[0]) * f
    const cy = a[1] + (b[1] - a[1]) * f
    for (const t of offsets) pts.push([cx + nx * t, cy + ny * t])
  }
  const colours = await samplePixelsAt(page, surface, pts)
  const lum = colours.map((c) => (c[0] + c[1] + c[2]) / 3)
  const widths: number[] = []
  for (let k = 0; k < steps; k++) {
    const row = lum.slice(k * offsets.length, (k + 1) * offsets.length)
    const background = Math.max(row[0], row[row.length - 1])
    const darkest = Math.min(...row)
    if (background - darkest < 40) continue
    widths.push((row.reduce((sum, v) => sum + Math.max(0, background - v), 0) * perStep) / (background - darkest))
  }
  if (widths.length === 0) return 0
  return widths.reduce((sum, w) => sum + w, 0) / widths.length
}

test('resizing the window with the viewer open keeps the line width in the viewer, and in the main view after closing', async ({ page }) => {
  const canvas = page.locator('canvas').first()
  const mainPx = async (p: Vec3): Promise<[number, number] | null> => {
    const q = await page.evaluate((w) => window.__hew_test!.worldToScreen(w), p)
    return q.behind ? null : [q.x, q.y]
  }
  const viewerPx = (root: Locator) => async (p: Vec3): Promise<[number, number] | null> => {
    const q = projectPx(await readCamera(root), p)
    return q.depth > 0 ? [q.x, q.y] : null
  }

  // The main view's edge before the Library is opened: the reference, at the starting window size.
  const edge = await longestCubeEdge(page, mainPx)
  const mainBefore = await lineWidth(page, canvas, [(await mainPx(edge[0]))!, (await mainPx(edge[1]))!])

  const root = await openPegInViewer(page)
  await settleCamera(page)
  const viewerBefore = await lineWidth(
    page,
    root,
    [(await viewerPx(root)(edge[0]))!, (await viewerPx(root)(edge[1]))!],
  )
  const boxBefore = await root.boundingBox()

  // Shorter than the viewer's own height at this width, so the viewer changes size.
  await page.setViewportSize({ width: 1000, height: 640 })
  await expect.poll(async () => (await root.boundingBox())?.height ?? 0).not.toBe(boxBefore?.height ?? 0)
  await settleCamera(page)
  const viewerAfter = await lineWidth(
    page,
    root,
    [(await viewerPx(root)(edge[0]))!, (await viewerPx(root)(edge[1]))!],
  )
  expect(viewerBefore).toBeGreaterThan(0.5)
  expect(Math.abs(viewerAfter - viewerBefore)).toBeLessThanOrEqual(1)

  await page.keyboard.press('Escape')
  await expect(root).toHaveCount(0)
  await page.keyboard.press('Escape')
  await expect(page.getByRole('dialog', { name: 'Library' })).not.toBeVisible()
  // The main view at the resized window: the same edge, measured where it now projects.
  await settleFrame(page)
  const mainAfter = await lineWidth(page, canvas, [(await mainPx(edge[0]))!, (await mainPx(edge[1]))!])
  expect(mainBefore).toBeGreaterThan(0.5)
  expect(Math.abs(mainAfter - mainBefore)).toBeLessThanOrEqual(1)
})
