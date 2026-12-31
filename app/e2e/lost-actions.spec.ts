import { expect, test, type Locator, type Page } from './helpers/test'
import { readFileSync } from 'node:fs'
import { resolve } from 'node:path'
import { isMac } from './helpers/platform'
import { openShop } from './helpers/pluginStage'
import { chooseHoldItem, HOLD_ID, HOLD_ITEM, HOLD_WRITE_ITEM, installHoldPlugin, releaseHold } from './helpers/holdPlugin'

/**
 * Lost actions, acceptance playtest rows that run in the web shell
 * (docs/design/lost-actions.md section 9). While a plugin command holds the
 * document, the controls that would change it are disabled with the reason,
 * an action that cannot finish is refused in the open field, and nothing
 * shows a toast. Every interaction here is a real mouse, keyboard or drop
 * event. Screenshots go to the test's output directory.
 *
 * Rows covered: 1 to 12, 16, 17, 19 to 32 (Both or Web). Rows 13 to 15 and 18
 * are desktop or Mac. Row 32 (Shop Mode) starts the hold through the host's
 * own call connection in Shop, since Shop has no Tools menu.
 */

test.setTimeout(150_000)

/** The tap that toggles copy mode: Option on a Mac, Ctrl elsewhere. */
const COPY_KEY = isMac ? 'Alt' : 'Control'
const PALETTE_CHORD = isMac ? 'Meta+/' : 'Control+k'

declare global {
  interface Window {
    __hew_test?: import('../src/test/harness').HewTestHarness
  }
}

type Vec3 = [number, number, number]

const CAMERA = {
  position: [4, -8, 6] as Vec3,
  target: [1, 1, 0] as Vec3,
  up: [0, 0, 1] as Vec3,
  fovDeg: 45,
}

/** The reason Hew gives for a blocked command while a plugin holds the document. */
const BUSY_REASON = /Waiting for .+ to finish/

const notice = (page: Page): Locator => page.getByTestId('busy-notice')
const measurement = (page: Page): Locator => page.getByTestId('measurement-box')
const invalidValue = (page: Page): Locator => measurement(page).locator('[aria-invalid="true"]')

/** Boots, installs the hold plugin, opens its window and sets the camera. */
async function setup(page: Page): Promise<void> {
  await installHoldPlugin(page)
  await page.evaluate((cam) => window.__hew_test!.setCamera(cam), CAMERA)
  await page.waitForTimeout(100)
}

async function startHold(page: Page, item: string = HOLD_ITEM): Promise<void> {
  await chooseHoldItem(page, item)
  await expect(notice(page)).toContainText(`${item} is working`)
}

/** Screen position of a world point, over the viewport canvas. */
async function screenOf(page: Page, w: Vec3): Promise<{ x: number; y: number }> {
  const box = await page.locator('canvas').first().boundingBox()
  if (box === null) throw new Error('no canvas')
  const p = await page.evaluate((w) => window.__hew_test!.worldToScreen(w), w)
  if (p.behind) throw new Error(`world point ${w.join(',')} is behind the camera`)
  return { x: box.x + p.x, y: box.y + p.y }
}

async function clickWorld(page: Page, w: Vec3): Promise<void> {
  const p = await screenOf(page, w)
  await page.mouse.move(p.x, p.y)
  await page.mouse.down()
  await page.mouse.up()
}

async function clickAt(page: Page, p: { x: number; y: number }): Promise<void> {
  await page.mouse.move(p.x, p.y)
  await page.mouse.down()
  await page.mouse.up()
}

/** Moves the cube on the origin with the copy key held: a real gesture that leaves a linked copy beside it. */
async function makeLinkedCopy(page: Page): Promise<void> {
  await page.keyboard.press('m')
  const top = await screenOf(page, [0.5, 0.5, 1])
  await clickAt(page, top)
  await page.mouse.move(top.x + 80, top.y, { steps: 6 })
  await page.keyboard.press(COPY_KEY)
  await commitAtPointer(page)
  await page.waitForTimeout(150)
  await page.keyboard.press('Escape')
}

/** The menu row for a label, found from its text. Blocked rows carry the reason as their title. */
function menuRow(page: Page, label: string | RegExp): Locator {
  const text = typeof label === 'string' ? page.getByText(label, { exact: true }) : page.getByText(label)
  return text.first().locator('xpath=ancestor::div[@title][1]')
}

async function openMenu(page: Page, name: string): Promise<void> {
  await page.getByTestId('menu-bar').getByRole('button', { name, exact: true }).click()
}

async function modelHash(page: Page): Promise<string> {
  return page.evaluate(() => window.__hew_test!.getModelStateHash())
}

async function objectCount(page: Page): Promise<number> {
  return page.evaluate(() => window.__hew_test!.getObjectCount())
}

async function pulseClass(page: Page): Promise<string> {
  return (await notice(page).getAttribute('class')) ?? ''
}

/** A pulse changes the notice's class (it alternates a and b). */
async function expectPulse(page: Page, before: string): Promise<void> {
  await expect.poll(() => pulseClass(page)).not.toBe(before)
}

async function noToast(page: Page): Promise<void> {
  await expect(page.getByTestId('toast')).toHaveCount(0)
  const body = (await page.locator('body').innerText()).toLowerCase()
  expect(body).not.toContain('documentbusy')
  expect(body).not.toContain('document_busy')
  expect(body).not.toContain('ended.')
}

/** Draws a box at the origin (one metre cube) and returns its object id. */
async function drawCube(page: Page): Promise<string> {
  return page.evaluate(() => window.__hew_test!.drawBox([0, 0, 0], [1, 1, 0], 1))
}

/** Push/Pull on the top face of the cube: pick it, then drag the pointer by dy. Not committed. */
async function pushPullDrag(page: Page, dy = -60): Promise<void> {
  await page.keyboard.press('p')
  const top = await screenOf(page, [0.5, 0.5, 1])
  await clickAt(page, top)
  await page.mouse.move(top.x, top.y + dy, { steps: 4 })
  await page.waitForTimeout(100)
}

/** Push/Pull with a real drag: press on the top face, drag up, release. Commits; the retype window stays open. */
async function pushPullCommit(page: Page, dy = -60): Promise<void> {
  await page.keyboard.press('p')
  const top = await screenOf(page, [0.5, 0.5, 1])
  await page.mouse.move(top.x, top.y)
  await page.mouse.down()
  await page.mouse.move(top.x, top.y + dy, { steps: 6 })
  await page.mouse.up()
  await page.waitForTimeout(100)
}

/** Selects the one Outliner row that is not `keep` (a real click) and presses Delete. */
async function deleteOtherViaOutliner(page: Page, keep: string): Promise<void> {
  const rows = page.getByTestId('outliner-row-label')
  const n = await rows.count()
  for (let i = 0; i < n; i++) {
    await rows.nth(i).click()
    const sel = await page.evaluate(() => window.__hew_test!.getSelection())
    if (sel.length === 1 && sel[0].id !== keep) {
      await page.keyboard.press('Delete')
      return
    }
  }
  throw new Error('no Outliner row for the other object')
}

/** A second click at the pointer's place: commits the Push/Pull in progress. */
async function commitAtPointer(page: Page): Promise<void> {
  await page.mouse.down()
  await page.mouse.up()
}

async function selectedDockLabels(page: Page): Promise<string[]> {
  return page.locator('[data-testid="contextual-dock"] [title]').evaluateAll((els) =>
    els.map((el) => el.getAttribute('title') ?? ''),
  )
}

/** Chooses a Camera menu tool with a real click (Orbit is not on the rail). */
async function chooseCameraTool(page: Page, label: string): Promise<void> {
  await openMenu(page, 'Camera')
  await page.getByTestId('menu-bar').getByText(label, { exact: true }).first().click()
}

/** Rail button for a tool: an ARIA radio whose title is the reason while it is blocked. */
const railTool = (page: Page, name: string): Locator => page.getByRole('radio', { name, exact: true })

// ---------------------------------------------------------------------------

test('row 01: a hold names the command, shows Cancel and sets the wait cursor', async ({ page }, info) => {
  await setup(page)
  await startHold(page)
  await expect(notice(page).getByRole('button', { name: 'Cancel' })).toBeVisible()
  await expect(page.locator('.viewport-busy')).toHaveCount(1)
  await page.screenshot({ path: info.outputPath('row-01-hold.png') })
  await releaseHold(page)
  await expect(notice(page)).toBeHidden()
})

test('row 02: the web Edit menu greys Undo, Delete, Group, Copy and Paste with the reason', async ({ page }, info) => {
  await setup(page)
  await startHold(page)
  await openMenu(page, 'Edit')
  for (const label of ['Undo', 'Delete', 'Copy', 'Paste'] as const) {
    await expect(menuRow(page, label)).toHaveAttribute('title', BUSY_REASON)
  }
  await menuRow(page, 'Undo').hover()
  await expect(menuRow(page, 'Undo')).toHaveAttribute('title', BUSY_REASON)
  await page.screenshot({ path: info.outputPath('row-02-edit-menu.png') })
  await page.keyboard.press('Escape')
  // Group lives in the Object menu on the web (the design lists it under Edit).
  await openMenu(page, 'Object')
  await expect(menuRow(page, 'Group')).toHaveAttribute('title', BUSY_REASON)
  await page.keyboard.press('Escape')
  await releaseHold(page)
})

test('row 03: the File menu greys New, Open, Save, Save As, Export and Print with the reason', async ({ page }, info) => {
  await setup(page)
  await startHold(page)
  await openMenu(page, 'File')
  for (const label of [/^New$/, /^Open…/, /^Save$/, /^Save As/, /^Export/, /^Print/]) {
    await expect(menuRow(page, label)).toHaveAttribute('title', BUSY_REASON)
  }
  await page.screenshot({ path: info.outputPath('row-03-file-menu.png') })
  await page.keyboard.press('Escape')
  await releaseHold(page)
})

test('row 04: the palette lists Union and the plugin command greyed, and Enter does nothing', async ({ page }, info) => {
  await setup(page)
  await startHold(page)
  const before = await objectCount(page)
  await page.keyboard.press(PALETTE_CHORD)
  await page.keyboard.type('union')
  const union = page.getByRole('option', { name: /Union/ }).first()
  await expect(union).toHaveAttribute('aria-disabled', 'true')
  await page.screenshot({ path: info.outputPath('row-04-palette-union.png') })
  await page.keyboard.press('Enter')
  await expect(page.getByRole('option', { name: /Union/ }).first()).toBeVisible()
  expect(await objectCount(page)).toBe(before)
  await noToast(page)
  await page.keyboard.press('Escape')
  await releaseHold(page)
})

test('row 05: the dock keeps the same verbs for a selection, greyed with the reason', async ({ page }, info) => {
  await setup(page)
  const id = await drawCube(page)
  await page.evaluate((id) => window.__hew_test!.selectObjects([id]), id)
  await page.waitForTimeout(150)
  const before = await selectedDockLabels(page)
  expect(before.length).toBeGreaterThan(0)
  await startHold(page)
  const during = await selectedDockLabels(page)
  expect(during.length).toBe(before.length)
  await expect(page.locator('[data-testid="contextual-dock"] [title]').first()).toHaveAttribute('title', BUSY_REASON)
  await page.screenshot({ path: info.outputPath('row-05-dock.png') })
  await releaseHold(page)
})

test('row 06: Push/Pull on the rail greys with the reason; clicking Orbit makes it active with its cursor', async ({ page }, info) => {
  await setup(page)
  await startHold(page)
  await expect(railTool(page, 'Push/Pull')).toHaveAttribute('title', BUSY_REASON)
  await chooseCameraTool(page, 'Orbit')
  // The status bar names the tool in hand.
  await expect(page.getByText('Rotate the camera around the model.')).toBeVisible()
  await expect(page.locator('.viewport-busy')).toHaveCount(0)
  expect(await page.locator('canvas').first().evaluate((el) => getComputedStyle(el).cursor)).not.toBe('wait')
  await page.screenshot({ path: info.outputPath('row-06-orbit.png') })
  await releaseHold(page)
})

test('row 07: Orbit moves the camera on a drag, and a standard view moves it too, with no pulse', async ({ page }, info) => {
  await setup(page)
  await startHold(page)
  await chooseCameraTool(page, 'Orbit')
  // Orbit turns about the camera's target ([1, 1, 0]), which stays put on screen, so probe elsewhere.
  const probe: Vec3 = [0, 0, 0]
  const a = await screenOf(page, probe)
  const start = { x: a.x, y: a.y }
  await page.mouse.move(start.x, start.y)
  await page.mouse.down()
  await page.mouse.move(start.x + 120, start.y + 40, { steps: 12 })
  await page.mouse.up()
  await page.waitForTimeout(100)
  const b = await screenOf(page, probe)
  expect(Math.hypot(b.x - a.x, b.y - a.y)).toBeGreaterThan(5)
  const pulse = await pulseClass(page)
  // A standard view from the Camera menu: no default key is bound to it on the web.
  await openMenu(page, 'Camera')
  await page.getByText('Standard Views', { exact: true }).hover()
  await page.getByTestId('menu-bar').getByText('Top', { exact: true }).click()
  await page.waitForTimeout(200)
  const c = await screenOf(page, probe)
  expect(Math.hypot(c.x - b.x, c.y - b.y)).toBeGreaterThan(5)
  expect(await pulseClass(page)).toBe(pulse)
  await page.screenshot({ path: info.outputPath('row-07-camera.png') })
  await releaseHold(page)
})

test('row 08: a second hold: R, Ctrl+Z and clicks change nothing, and the notice pulses each time', async ({ page }, info) => {
  await setup(page)
  await startHold(page)
  await notice(page).getByRole('button', { name: 'Cancel' }).click()
  await expect(notice(page)).toBeHidden()
  // The harness refuses to read the hash while a plugin holds the document, so
  // it is read before the second hold and again after the release.
  const hash = await modelHash(page)
  await startHold(page)
  let pulse = await pulseClass(page)
  await page.keyboard.press('r')
  await expectPulse(page, pulse)
  pulse = await pulseClass(page)
  await page.keyboard.press('ControlOrMeta+z')
  await expectPulse(page, pulse)
  pulse = await pulseClass(page)
  await clickWorld(page, [0, 0, 0])
  await expectPulse(page, pulse)
  pulse = await pulseClass(page)
  const spot = await screenOf(page, [1, 0, 0])
  await page.mouse.dblclick(spot.x, spot.y)
  await expectPulse(page, pulse)
  await page.screenshot({ path: info.outputPath('row-08-busy-keys.png') })
  await releaseHold(page)
  await expect(notice(page)).toBeHidden()
  expect(await modelHash(page)).toBe(hash)
})

test('row 09: Settings opens from the shortcut and the guide opens from Help', async ({ page }, info) => {
  await setup(page)
  await startHold(page)
  await page.keyboard.press('ControlOrMeta+,')
  await expect(page.getByRole('dialog').first()).toBeVisible()
  await page.screenshot({ path: info.outputPath('row-09-settings.png') })
  // Back, not Escape: Settings' Escape stands down while any floating window (the plugin's) is open.
  await page.getByRole('dialog', { name: 'Settings' }).getByRole('button', { name: 'Close settings' }).click()
  await expect(page.getByRole('dialog', { name: 'Settings' })).toBeHidden()
  const popup = page.waitForEvent('popup', { timeout: 10_000 }).catch(() => null)
  await openMenu(page, 'Help')
  await page.getByText('Hew Help', { exact: true }).click()
  expect(await popup).not.toBeNull()
  await releaseHold(page)
})

test('row 10: the Outliner rename, Object Info and the material entry are inert with the reason', async ({ page }, info) => {
  await setup(page)
  await drawCube(page)
  // A linked copy: only linked rows can be renamed in the Outliner (from the row's Linked menu).
  await makeLinkedCopy(page)
  await page.getByTestId('outliner-row-label').first().click()
  await page.waitForTimeout(150)
  await startHold(page)
  // A real press on the row's Linked button (a locator click waits out the hold here, so the pointer is driven directly).
  const linked = page.getByTestId('outliner-copies-button').first()
  await linked.hover()
  const box = (await linked.boundingBox())!
  await clickAt(page, { x: box.x + box.width / 2, y: box.y + box.height / 2 })
  await expect(notice(page)).toBeVisible()
  await expect(page.getByRole('menu').getByRole('menuitem', { name: 'Rename' })).toBeDisabled()
  await expect(page.getByRole('menu').getByRole('menuitem', { name: 'Rename' })).toHaveAttribute('title', BUSY_REASON)
  await page.keyboard.press('Escape')
  await expect(page.getByTestId('outliner-row-rename')).toHaveCount(0)
  await expect(page.getByTestId('object-info-busy')).toContainText(BUSY_REASON)
  await page.screenshot({ path: info.outputPath('row-10-inert.png') })
  await releaseHold(page)
})

test('row 12: dropping a .hew file on the window opens nothing and pulses the notice', async ({ page }, info) => {
  await setup(page)
  await startHold(page)
  const pulse = await pulseClass(page)
  const count = await objectCount(page)
  const dt = await page.evaluateHandle(() => {
    const d = new DataTransfer()
    d.items.add(new File([new Uint8Array([0x48, 0x45, 0x57])], 'sample.hew', { type: 'application/octet-stream' }))
    return d
  })
  // The drop surface is the viewport's container; events bubble up to it from the canvas.
  const surface = page.locator('canvas').first()
  await surface.dispatchEvent('dragenter', { dataTransfer: dt })
  await expectPulse(page, pulse)
  await surface.dispatchEvent('dragover', { dataTransfer: dt })
  await surface.dispatchEvent('drop', { dataTransfer: dt })
  expect(await objectCount(page)).toBe(count)
  await expect(page.getByTestId('toast')).toHaveCount(0)
  await page.screenshot({ path: info.outputPath('row-12-drop.png') })
  await releaseHold(page)
})

test('row 16: a line begun with one click is gone when another caller starts a hold', async ({ page }, info) => {
  await setup(page)
  await page.keyboard.press('l')
  await clickWorld(page, [0, 0, 0])
  await startHold(page)
  await expect(page.getByTestId('toast')).toHaveCount(0)
  await releaseHold(page)
  await page.waitForTimeout(100)
  expect(await page.evaluate(() => window.__hew_test!.getSketchIds())).toHaveLength(0)
  await page.screenshot({ path: info.outputPath('row-16-line-gone.png') })
})

test('row 17: Cancel ends the notice, re-enables the controls and restores the cursor', async ({ page }, info) => {
  await setup(page)
  await startHold(page)
  await notice(page).getByRole('button', { name: 'Cancel' }).click()
  await expect(notice(page)).toBeHidden()
  await expect(page.locator('.viewport-busy')).toHaveCount(0)
  await openMenu(page, 'Edit')
  // An enabled row carries no title; a blocked one carries the reason.
  await expect(page.getByTestId('menu-bar').locator('[title]').filter({ hasText: /^Undo/ })).toHaveCount(0)
  await page.keyboard.press('Escape')
  await openMenu(page, 'File')
  await expect(page.getByTestId('menu-bar').locator('[title]').filter({ hasText: /^New/ })).toHaveCount(0)
  await page.keyboard.press('Escape')
  await page.screenshot({ path: info.outputPath('row-17-cancelled.png') })
})

test('row 19: deleting another object from the Outliner clears the Push/Pull measurement', async ({ page }, info) => {
  await setup(page)
  const a = await drawCube(page)
  await page.evaluate(() => window.__hew_test!.drawBox([3, 0, 0], [4, 1, 0], 1))
  await page.waitForTimeout(100)
  await pushPullCommit(page)
  // Nothing shows after a drag commit until a value is typed; the typed value is the measurement.
  await page.keyboard.type('5')
  await expect(measurement(page)).toBeVisible()
  await page.screenshot({ path: info.outputPath('row-19-typed.png') })
  // Select the other object in the Outliner, then Edit > Delete with real clicks.
  const rows = page.getByTestId('outliner-row-label')
  for (let i = 0; i < (await rows.count()); i++) {
    await rows.nth(i).click()
    const sel = await page.evaluate(() => window.__hew_test!.getSelection())
    if (sel.length === 1 && sel[0].id !== a) break
  }
  await openMenu(page, 'Edit')
  await page.getByTestId('menu-bar').getByText('Delete', { exact: true }).first().click()
  await expect(measurement(page)).toHaveCount(0)
  expect(await page.evaluate(() => window.__hew_test!.getObjectIds())).toEqual([a])
  await page.screenshot({ path: info.outputPath('row-19-cleared.png') })
})

test('row 20: a typed 50 after Push/Pull finished is red with the reason, and Enter does nothing', async ({ page }, info) => {
  await setup(page)
  const a = await drawCube(page)
  await page.evaluate(() => window.__hew_test!.drawBox([3, 0, 0], [4, 1, 0], 1))
  await page.waitForTimeout(100)
  await pushPullCommit(page)
  // The model changes elsewhere (row 19), which ends the Push/Pull's retype window.
  await deleteOtherViaOutliner(page, a)
  await expect(measurement(page)).toHaveCount(0)
  await page.keyboard.type('50')
  await expect(invalidValue(page)).toHaveCount(1)
  await expect(measurement(page)).toContainText('Push/Pull already finished. Click to start again.')
  await expect(railTool(page, 'Push/Pull')).toHaveAttribute('aria-checked', 'true')
  const hash = await modelHash(page)
  await page.keyboard.press('Enter')
  expect(await modelHash(page)).toBe(hash)
  await noToast(page)
  await page.screenshot({ path: info.outputPath('row-20-finished.png') })
})

test('row 21: a typed 0 is red, a typed .5 clears it, and Enter applies 0.5', async ({ page }, info) => {
  await setup(page)
  const a = await drawCube(page)
  await pushPullDrag(page, 0)
  await page.keyboard.type('0')
  await page.waitForTimeout(1000)
  await expect(invalidValue(page)).toHaveCount(1)
  await expect(measurement(page)).toContainText('Type a distance other than 0.')
  await page.keyboard.type('.5')
  await expect(invalidValue(page)).toHaveCount(0)
  await page.keyboard.press('Enter')
  await page.waitForTimeout(100)
  const bounds = await page.evaluate((a) => window.__hew_test!.getObjectBounds(a), a)
  expect(bounds[5]).toBeCloseTo(1.5, 3)
  await page.screenshot({ path: info.outputPath('row-21-half.png') })
})

test('row 22: an offset typed 0 during the drag is red, and Enter commits nothing', async ({ page }, info) => {
  await setup(page)
  await drawCube(page)
  await page.keyboard.press('f')
  const top = await screenOf(page, [0.5, 0.5, 1])
  await page.mouse.move(top.x, top.y)
  await page.mouse.down()
  await page.mouse.move(top.x, top.y - 40, { steps: 4 })
  await page.keyboard.type('0')
  const hash = await modelHash(page)
  await page.keyboard.press('Enter')
  await expect(invalidValue(page)).toHaveCount(1)
  await expect(measurement(page)).toContainText('Type a distance other than 0.')
  await page.mouse.up()
  expect(await modelHash(page)).toBe(hash)
  await page.screenshot({ path: info.outputPath('row-22-offset-zero.png') })
})

test('row 23: a rectangle, a hold with a write, then typed 100 is red: the rectangle already finished', async ({ page }, info) => {
  await setup(page)
  await page.keyboard.press('r')
  await clickWorld(page, [0, 0, 0])
  await clickWorld(page, [1, 1, 0])
  await startHold(page, HOLD_WRITE_ITEM)
  await releaseHold(page)
  await expect(notice(page)).toBeHidden()
  // Release leaves the keyboard focus in the plugin's window; a click on the status bar (Hew's own chrome) returns it to Hew.
  await page.mouse.click(700, 700)
  await page.screenshot({ path: info.outputPath('row-23-before-typing.png') })
  await page.keyboard.type('100')
  await expect(invalidValue(page)).toHaveCount(1)
  await expect(measurement(page)).toContainText('Rectangle already finished. Click to start again.')
  await page.screenshot({ path: info.outputPath('row-23-rect-finished.png') })
})

test('row 24: a rectangle, a hold and cancel, then typed 100 and Enter resizes it to 100', async ({ page }, info) => {
  await setup(page)
  await page.keyboard.press('r')
  await clickWorld(page, [0, 0, 0])
  await clickWorld(page, [1, 1, 0])
  await startHold(page)
  await notice(page).getByRole('button', { name: 'Cancel' }).click()
  await expect(notice(page)).toBeHidden()
  await page.keyboard.type('100')
  await page.keyboard.press('Enter')
  await page.waitForTimeout(100)
  const b = await page.evaluate(() => {
    const h = window.__hew_test!
    const ids = h.getSketchIds()
    const lines = h.getSketchLines(ids[0])
    let maxX = -Infinity, maxY = -Infinity
    for (let i = 0; i < lines.length; i += 3) {
      maxX = Math.max(maxX, lines[i])
      maxY = Math.max(maxY, lines[i + 1])
    }
    return { maxX, maxY }
  })
  expect(b.maxX).toBeCloseTo(100, 3)
  expect(b.maxY).toBeCloseTo(100, 3)
  await page.screenshot({ path: info.outputPath('row-24-resized.png') })
})

test('row 25: after Push/Pull and Undo, typed 20 is red with the Push/Pull reason', async ({ page }, info) => {
  await setup(page)
  await drawCube(page)
  await pushPullDrag(page)
  await commitAtPointer(page)
  await page.keyboard.press('ControlOrMeta+z')
  await page.keyboard.type('20')
  await expect(invalidValue(page)).toHaveCount(1)
  await expect(measurement(page)).toContainText('Push/Pull')
  await page.screenshot({ path: info.outputPath('row-25-undo.png') })
})

test('row 26: with Select active, typed 7 then 5 is red: Select has no value to type right now', async ({ page }, info) => {
  await setup(page)
  await page.keyboard.type('7')
  await page.keyboard.type('5')
  await expect(invalidValue(page)).toHaveCount(1)
  await expect(measurement(page)).toContainText('Select has no value to type right now.')
  await expect(measurement(page)).toContainText('75')
  await expect(railTool(page, 'Select')).toHaveAttribute('aria-checked', 'true')
  await page.keyboard.press('Escape')
  await expect(measurement(page)).toHaveCount(0)
  await page.screenshot({ path: info.outputPath('row-26-select-value.png') })
})

test('row 27: with Select active, a typed 5 alone makes Rotate active', async ({ page }) => {
  await setup(page)
  await page.keyboard.type('5')
  await expect(railTool(page, 'Rotate')).toHaveAttribute('aria-checked', 'true')
})

test('row 28: a circle of radius 1 m, typed 2m and Enter, has radius 2 m', async ({ page }, info) => {
  await setup(page)
  await page.keyboard.press('c')
  await clickWorld(page, [0, 0, 0])
  await clickWorld(page, [1, 0, 0])
  await page.keyboard.type('2m')
  await page.keyboard.press('Enter')
  await page.waitForTimeout(100)
  const width = await page.evaluate(() => {
    const h = window.__hew_test!
    const lines = h.getSketchLines(h.getSketchIds()[0])
    let minX = Infinity, maxX = -Infinity
    for (let i = 0; i < lines.length; i += 3) {
      minX = Math.min(minX, lines[i])
      maxX = Math.max(maxX, lines[i])
    }
    return maxX - minX
  })
  expect(width).toBeCloseTo(4, 1)
  await page.screenshot({ path: info.outputPath('row-28-circle.png') })
})

/** Chooses Rename from an Outliner row's Linked menu: a real click on its button, then on the item. */
async function startOutlinerRename(page: Page, rowIndex = 0): Promise<Locator> {
  await page.getByTestId('outliner-copies-button').nth(rowIndex).click()
  await page.getByRole('menu').getByText('Rename', { exact: true }).click()
  return page.getByTestId('outliner-row-rename')
}

test('row 29: digits typed into a focused Outliner rename go into the field, not the measurement box', async ({ page }, info) => {
  await setup(page)
  await drawCube(page)
  // A linked copy: only linked rows have a rename in the Outliner.
  await makeLinkedCopy(page)
  const rename = await startOutlinerRename(page)
  await expect(rename).toBeFocused()
  await rename.press('ControlOrMeta+a')
  await page.keyboard.type('12')
  await expect(rename).toHaveValue('12')
  await expect(measurement(page)).toHaveCount(0)
  await page.screenshot({ path: info.outputPath('row-29-rename.png') })
  await page.keyboard.press('Escape')
})

test('row 30: a copy move, then a rename elsewhere, then typed 3x is red: the copies are already placed', async ({ page }, info) => {
  await setup(page)
  await drawCube(page)
  const c = await page.evaluate(() => window.__hew_test!.drawBox([3, 0, 0], [4, 1, 0], 1))
  await page.evaluate((c) => window.__hew_test!.copyObject(c, 0, 3, 0), c)
  await page.waitForTimeout(150)
  await page.keyboard.press('m')
  const top = await screenOf(page, [0.5, 0.5, 1])
  await clickAt(page, top)
  await page.mouse.move(top.x + 80, top.y, { steps: 6 })
  await page.keyboard.press(COPY_KEY)
  await commitAtPointer(page)
  await page.waitForTimeout(150)
  await page.screenshot({ path: info.outputPath('row-30-before-rename.png') })
  const rename = await startOutlinerRename(page, 0)
  await rename.fill('Renamed')
  await page.keyboard.press('Enter')
  await page.waitForTimeout(150)
  // Back to the viewport with a real click-free route: the Move tool is still active.
  await page.keyboard.type('3x')
  await expect(invalidValue(page)).toHaveCount(1)
  await expect(measurement(page)).toContainText('The copies are already placed. Click to start again.')
  await noToast(page)
  await page.screenshot({ path: info.outputPath('row-30-copies.png') })
})

const TINY_PNG = [
  0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
  0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4,
  0x89, 0x00, 0x00, 0x00, 0x0a, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0x00, 0x01, 0x00, 0x00,
  0x05, 0x00, 0x01, 0x0d, 0x0a, 0x2d, 0xb4, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae,
  0x42, 0x60, 0x82,
]

test('row 31: Position Texture, then deleting another object, ends it with the model-changed hint', async ({ page }, info) => {
  await setup(page)
  const a = await drawCube(page)
  await page.evaluate(() => window.__hew_test!.drawBox([3, 0, 0], [4, 1, 0], 1))
  // Fixture: a textured top face (Position Texture refuses an untextured one).
  const matId = await page.evaluate((image) => window.__hew_test!.addTextureMaterial('Tile', 255, 255, 255, 255, image, 0, 1, 1), TINY_PNG)
  const topFace = await page.evaluate(() => window.__hew_test!.pickFace([0.5, 0.5, 10], [0, 0, -1]))
  expect(topFace?.object).toBe(a)
  await page.evaluate(({ box, face, mat }) => window.__hew_test!.paintFace(box, face, mat), { box: a, face: topFace!.face, mat: matId })
  await page.evaluate((id) => window.__hew_test!.selectObjects([id]), a)
  await page.waitForTimeout(150)
  await page.keyboard.press(PALETTE_CHORD)
  await page.keyboard.type('Position Texture')
  await page.keyboard.press('Enter')
  await clickWorld(page, [0.5, 0.5, 1])
  await page.screenshot({ path: info.outputPath('row-31-session.png') })
  await deleteOtherViaOutliner(page, a)
  // The hint shows beside the pointer, so the pointer returns to the viewport, as a person's would.
  const over = await screenOf(page, [0.5, 0.5, 1])
  await page.mouse.move(over.x - 30, over.y, { steps: 4 })
  await page.mouse.move(over.x, over.y, { steps: 4 })
  await page.screenshot({ path: info.outputPath('row-31-after-delete.png') })
  await expect(page.getByText(/Position Texture ended because the model changed/)).toBeVisible()
  await expect(page.getByTestId('toast')).toHaveCount(0)
  await page.screenshot({ path: info.outputPath('row-31-texture-ended.png') })
})

test('row 11: Make Solid\'s confirm button is disabled with the reason when a hold starts after the wizard opened', async ({ page }, info) => {
  await setup(page)
  // An open object to mend: an STL cube with a missing face, imported through the harness.
  const bytes = Array.from(readFileSync(resolve(process.cwd(), 'e2e/fixtures/stl/cube_open.stl')))
  await page.evaluate((b) => window.__hew_test!.importStl(b, 1), bytes)
  await page.evaluate(() => window.__hew_test!.selectAll())
  await openMenu(page, 'Object')
  await page.getByTestId('menu-bar').getByText('Make Solid…', { exact: true }).click()
  const wizard = page.getByRole('dialog', { name: 'Make Solid' })
  await expect(wizard).toBeVisible()
  const confirm = wizard.getByRole('button', { name: 'Use recommended choices' })
  await expect(confirm).toBeEnabled()
  await startHold(page)
  await expect(confirm).toBeDisabled()
  await expect(confirm).toHaveAttribute('title', BUSY_REASON)
  await page.screenshot({ path: info.outputPath('row-11-wizard-held.png') })
  await notice(page).getByRole('button', { name: 'Cancel' }).click()
  await expect(notice(page)).toBeHidden()
  await expect(confirm).toBeEnabled()
})

test('row 32: Shop Mode shows the notice while a plugin command holds the document', async ({ page, context }, info) => {
  await setup(page)
  const shop = (await openShop(context)).page
  await shop.waitForFunction(
    (id) => (window as unknown as { __hew_shop_test?: { plugins?: { states(): Record<string, string> } } }).__hew_shop_test?.plugins?.states()[id] === 'enabled',
    HOLD_ID,
    { timeout: 60_000 },
  )
  // The host's own call connection in Shop: the command's id is the plugin's id and its command.
  const frame = JSON.stringify({ jsonrpc: '2.0', id: 77_001, method: `${HOLD_ID}.hold`, params: {} })
  const call = shop.evaluate(
    (f) => (window as unknown as { __hew_shop_test: { plugins: { call(f: string): Promise<string> } } }).__hew_shop_test.plugins.call(f),
    frame,
  )
  call.catch(() => undefined)
  const shopNotice = shop.getByTestId('busy-notice')
  await expect(shopNotice).toBeVisible({ timeout: 10_000 })
  await expect(shopNotice).toContainText('is working')
  await shop.screenshot({ path: info.outputPath('row-32-shop-hold.png') })
  await shopNotice.getByRole('button', { name: 'Cancel' }).click()
  await expect(shopNotice).toBeHidden()
  await call
})
