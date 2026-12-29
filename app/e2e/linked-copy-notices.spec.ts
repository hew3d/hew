import { watchNotices } from './helpers/evidence'
import { test, expect, type Page } from './helpers/test'

/**
 * Linked-copy notices: a rename, a paint or a shape edit that lands on more
 * copies than the one touched says so once it has happened, with one button
 * that takes it back. The edits are real pointer and keyboard gestures; the
 * harness sets the scene up and reads the model back. `apiDispatch` stands for
 * every writer that is not the person (API, bus, MCP, plugins).
 */

declare global {
  interface Window {
    __hew_test?: import('../src/test/harness').HewTestHarness
  }
}

type Vec3 = [number, number, number]

// Has failed once in many runs with nothing to show why, and the retry that
// Playwright traces by default passes. Keep the trace of the attempt that failed.
test.use({ trace: 'retain-on-failure' })

const KEY = 'hew.settings.linkedCopyNotices'
const SWITCH = 'Tell me when a change reaches linked copies'
const RENAMED = 'Renamed all 4 copies.'
const PAINTED = 'Painted all 4 copies.'
const SHAPED = 'This also changed 3 copies, 1 of them a different size.'
const ANY_NOTICE = /Renamed all \d+ cop|Painted all \d+ cop|This also changed \d+ cop/

const CAMERA = { position: [11, -13, 13] as Vec3, target: [7, 1, 0.5] as Vec3, up: [0, 0, 1] as Vec3, fovDeg: 45 }

type Counts = { on: boolean; rename: number; paint: number; shape: number }
const ZERO: Counts = { on: true, rename: 0, paint: 0, shape: 0 }

// ------------------------------------------------------------------ plumbing

async function boot(page: Page, seed?: Partial<Counts>): Promise<void> {
  if (seed !== undefined) {
    await page.addInitScript(
      ([key, value]) => {
        if (localStorage.getItem(key) === null) localStorage.setItem(key, value)
      },
      [KEY, JSON.stringify({ ...ZERO, ...seed })] as const,
    )
  }
  await page.goto('/')
  await page.waitForFunction(() => window.__hew_test?.isReady() === true, null, { timeout: 15_000 })
  await page.evaluate((cam) => window.__hew_test!.setCamera(cam), CAMERA)
  await page.waitForTimeout(100)
}

async function pagePoint(page: Page, w: Vec3): Promise<{ x: number; y: number }> {
  const box = await page.locator('canvas').first().boundingBox()
  if (box === null) throw new Error('no canvas')
  const p = await page.evaluate((w) => window.__hew_test!.worldToScreen(w), w)
  if (p.behind) throw new Error(`world point ${w.join(',')} is behind the camera`)
  return { x: box.x + p.x, y: box.y + p.y }
}

async function moveToWorld(page: Page, w: Vec3): Promise<void> {
  const p = await pagePoint(page, w)
  await page.mouse.move(p.x - 3, p.y - 3)
  await page.mouse.move(p.x, p.y)
  await page.waitForTimeout(60)
}

async function clickWorld(page: Page, w: Vec3, ...modifiers: ('Control' | 'Shift')[]): Promise<void> {
  await moveToWorld(page, w)
  for (const m of modifiers) await page.keyboard.down(m)
  await page.mouse.down()
  await page.mouse.up()
  for (const m of modifiers) await page.keyboard.up(m)
  await page.waitForTimeout(120)
}

async function copyKey(page: Page): Promise<void> {
  const mac = await page.evaluate(() => /Mac|iPod|iPhone|iPad/.test(navigator.platform))
  await page.keyboard.press(mac ? 'Alt' : 'Control')
}

const top = (i: number, z = 1): Vec3 => [1 + 4 * i, 1, z]

interface Legs {
  /** The four copies, left to right (x = 0, 4, 8, 12). */
  ids: string[]
  def: string
}

async function instanceUnder(page: Page, w: Vec3): Promise<string> {
  const hit = await page.evaluate((w) => window.__hew_test!.pickFace([w[0], w[1], 20], [0, 0, -1]), w)
  expect(hit?.instance).toBeTruthy()
  return hit!.instance!
}

/** Select `node`, then Move + copy it 4 m along X three times, by hand. */
async function copyThrice(page: Page): Promise<Legs> {
  await page.waitForFunction(() => window.__hew_test!.getSelection().length === 1)
  await page.keyboard.press('m')
  await copyKey(page)
  await clickWorld(page, [1, 1, 0])
  await page.keyboard.press('ArrowRight')
  await moveToWorld(page, [5, 1, 0])
  await page.keyboard.type('4')
  await page.keyboard.press('Enter')
  await page.waitForTimeout(100)
  await page.keyboard.type('x3')
  await page.keyboard.press('Enter')
  await page.waitForTimeout(150)
  await page.keyboard.press('Space')
  await page.evaluate(() => window.__hew_test!.selectNodes([]))
  await page.waitForFunction(() => window.__hew_test!.getSelection().length === 0)
  const ids: string[] = []
  for (let i = 0; i < 4; i++) ids.push(await instanceUnder(page, [0.5 + 4 * i, 1, 0]))
  const def = (await page.evaluate((c) => window.__hew_test!.getInstanceDef(c), ids[0]))!
  expect(await page.evaluate((d) => window.__hew_test!.getInstancesOf(d), def)).toHaveLength(4)
  return { ids, def }
}

/** Four linked copies of one unpainted 2 x 2 x 1 solid. */
async function fourCopies(page: Page, seed?: Partial<Counts>): Promise<Legs> {
  await boot(page, seed)
  await page.evaluate(() => {
    const h = window.__hew_test!
    h.selectObjects([h.drawBox([0, 0, 0], [2, 2, 0], 1)])
  })
  return copyThrice(page)
}

/** Scale the copy at x = 4i about its own base center, as setup (not counted). */
async function scaleCopy(page: Page, i: number, factors: Vec3): Promise<void> {
  const reply = await page.evaluate(
    ([x, factors]) => {
      const h = window.__hew_test!
      const call = (method: string, params: unknown) => h.apiDispatch({ method, params })
      const list = (call('hew.query.occurrences', { kinds: ['instance'] }).result as { occurrences: { id: string }[] }).occurrences
      for (const o of list) {
        const r = call('hew.entity.scale', { ids: [o.id], anchor: [x, 1, 0], factors: [1, 1, 1] })
        if (r.error !== undefined) return r
      }
      // Find the occurrence whose bounds start at x - 1.
      for (const o of list) {
        const e = JSON.stringify(call('hew.query.entity', { id: o.id }).result)
        const m = /"min":\[(-?[0-9.e+-]+)/.exec(e)
        if (m !== null && Math.abs(Number(m[1]) - (x - 1)) < 1e-6) {
          return call('hew.entity.scale', { ids: [o.id], anchor: [x, 1, 0], factors })
        }
      }
      return { error: { code: 0, message: `no occurrence at x ${x}: ${JSON.stringify(call('hew.query.entity', { id: list[0].id }).result)}` } }
    },
    [1 + 4 * i, factors] as const,
  )
  expect(reply.error).toBeUndefined()
  await page.waitForTimeout(150)
}

async function material(page: Page, name = 'Notice Red', rgb: Vec3 = [220, 40, 40]): Promise<string> {
  return page.evaluate(([n, c]) => window.__hew_test!.addMaterial(n, c[0], c[1], c[2], 255), [name, rgb] as const)
}

/** Arm the Paint tool with a material from the palette. */
async function paintWith(page: Page, name = 'Notice Red'): Promise<void> {
  const swatch = page.getByTitle(name)
  if (!(await swatch.isVisible().catch(() => false))) await page.getByRole('button', { name: 'Materials', exact: true }).click()
  await swatch.click()
  await expect(page.getByText(/Click a face to paint it with the current material/i)).toBeVisible()
}

/** Paint the top face the copies share, so Ctrl+Shift has a color to replace
 *  in all of them. On a copy with no color it paints that copy alone. */
async function colorTheCopies(page: Page): Promise<void> {
  const blue = await material(page, 'Notice Blue', [40, 40, 220])
  await page.evaluate(
    ([w, m]) => {
      const h = window.__hew_test!
      const hit = h.pickFace([w[0], w[1], 20], [0, 0, -1])!
      h.paintFace(hit.object, hit.face, m)
    },
    [top(1), blue] as const,
  )
}

/** Double-click into copy `i` with Select. */
async function enter(page: Page, i: number, z = 1): Promise<void> {
  await page.keyboard.press('Space')
  const p = await pagePoint(page, top(i, z))
  await page.mouse.move(p.x, p.y)
  await page.mouse.click(p.x, p.y, { clickCount: 2 })
  await page.waitForTimeout(250)
}

const session = (page: Page) => page.evaluate(() => window.__hew_test!.getExplodeSessionInstance())
const hash = (page: Page) => page.evaluate(() => window.__hew_test!.getModelStateHash())
const depth = (page: Page) => page.evaluate(() => window.__hew_test!.getUndoDepth())
const counts = (page: Page): Promise<Counts> =>
  page.evaluate(([key, zero]) => JSON.parse(localStorage.getItem(key) ?? zero) as Counts, [KEY, JSON.stringify(ZERO)] as const)
const ownMaterials = (page: Page, ids: string[]) =>
  page.evaluate((ids) => ids.map((i) => window.__hew_test!.getInstanceMaterial(i)), ids)
/** The color the face under `w` gets from the shared shape: its own paint,
 *  else its solid's base. */
const faceAt = (page: Page, w: Vec3) =>
  page.evaluate((w) => {
    const h = window.__hew_test!
    const hit = h.pickFace([w[0], w[1], 20], [0, 0, -1])!
    const m = h.getFaceMaterial(hit.object, hit.face)!
    return m.face ?? m.objectDefault
  }, w)

const toast = (page: Page, text: string | RegExp) => page.getByTestId('toast').filter({ hasText: text })
const action = (page: Page, text: string | RegExp, name: 'Only this one' | 'Undo') =>
  toast(page, text).getByRole('button', { name, exact: true })

async function expectNoNotice(page: Page): Promise<void> {
  await page.waitForTimeout(250)
  await expect(toast(page, ANY_NOTICE)).toHaveCount(0)
}

/** A closing event closes the toast well before its own eight seconds. */
async function expectClosed(page: Page): Promise<void> {
  await expect(toast(page, ANY_NOTICE)).toHaveCount(0, { timeout: 1500 })
}

const rowLabels = (page: Page) => page.getByTestId('outliner-row-label').allTextContents()

async function renameRow(page: Page, row: number, name: string): Promise<void> {
  await page.getByTestId('outliner-copies-button').nth(row).click()
  await page.getByRole('menu').getByRole('menuitem', { name: 'Rename' }).click()
  const input = page.getByTestId('outliner-row-rename')
  await input.fill(name)
  await input.press('Enter')
  await page.waitForTimeout(150)
}

async function pushTop(page: Page, at: Vec3, distance = '0.5'): Promise<void> {
  await page.keyboard.press('p')
  await clickWorld(page, at)
  await page.keyboard.type(distance)
  await page.keyboard.press('Enter')
  await page.waitForTimeout(200)
}

const heightAt = (page: Page, w: Vec3) =>
  page.evaluate((w) => {
    const h = window.__hew_test!
    const b = h.getObjectBounds(h.pickFace([w[0], w[1], 20], [0, 0, -1])!.object)
    return b[5] - b[2]
  }, w)

async function openEditingSettings(page: Page) {
  await page.getByRole('button', { name: 'Settings', exact: true }).click()
  await page.getByRole('tab', { name: 'Editing' }).click()
  return page.getByRole('checkbox', { name: SWITCH })
}

async function undoKey(page: Page): Promise<void> {
  await page.keyboard.press('ControlOrMeta+z')
  await page.waitForTimeout(150)
}

// -------------------------------------------------------------------- rename

test.describe('rename notice', () => {
  test('outliner_rename_of_a_shared_name_says_all_four_and_only_this_one_is_one_undo_step', async ({ page }) => {
    await fourCopies(page)
    const labels = await rowLabels(page)
    const before = await hash(page)
    const d = await depth(page)
    await renameRow(page, 1, 'Leg')
    expect((await rowLabels(page)).filter((l) => l === 'Leg')).toHaveLength(4)
    await action(page, RENAMED, 'Only this one').click()
    await expectClosed(page)
    const after = await rowLabels(page)
    expect(after.filter((l) => l === 'Leg')).toHaveLength(1)
    expect(after.filter((l, i) => l === labels[i])).toHaveLength(labels.length - 1)
    expect(await depth(page)).toBe(d + 1)
    await undoKey(page)
    expect(await hash(page)).toBe(before)
  })

  test('a_copy_with_its_own_name_is_not_counted_among_the_renamed', async ({ page }) => {
    const { ids } = await fourCopies(page)
    await page.evaluate((id) => window.__hew_test!.setNodeName('instance', id, 'Solo'), ids[3])
    await page.waitForTimeout(150)
    const row = (await rowLabels(page)).findIndex((l) => l !== 'Solo')
    // Rows with a Linked button follow document order, as the labels do.
    await renameRow(page, row, 'Leg')
    await expect(toast(page, 'Renamed all 3 copies.')).toBeVisible()
  })

  test('renaming_a_copy_that_has_its_own_name_says_nothing', async ({ page }) => {
    const { ids } = await fourCopies(page)
    await page.evaluate((id) => window.__hew_test!.setNodeName('instance', id, 'Solo'), ids[0])
    await page.waitForTimeout(150)
    await renameRow(page, (await rowLabels(page)).indexOf('Solo'), 'Other')
    expect(await rowLabels(page)).toContain('Other')
    expect(await rowLabels(page)).not.toContain('Solo')
    await expectNoNotice(page)
    expect((await counts(page)).rename).toBe(0)
  })

  test('clearing_the_shared_name_offers_undo', async ({ page }) => {
    await fourCopies(page)
    await renameRow(page, 0, 'Leg')
    await expect(toast(page, RENAMED)).toBeVisible()
    const named = await hash(page)
    const d = await depth(page)
    await renameRow(page, 0, '')
    expect(await rowLabels(page)).not.toContain('Leg')
    await action(page, RENAMED, 'Undo').click()
    await expectClosed(page)
    expect(await hash(page)).toBe(named)
    expect(await depth(page)).toBe(d)
    expect((await counts(page)).rename).toBe(2)
  })

  test('clearing_a_name_that_was_already_empty_says_nothing', async ({ page }) => {
    await fourCopies(page)
    const d = await depth(page)
    await renameRow(page, 0, '')
    expect(await depth(page)).toBe(d)
    await expectNoNotice(page)
    expect((await counts(page)).rename).toBe(0)
  })

  test('object_info_name_of_one_linked_copy_says_nothing', async ({ page }) => {
    const { ids } = await fourCopies(page)
    await page.evaluate((id) => window.__hew_test!.selectNodes([{ kind: 'instance', id }]), ids[1])
    const field = page.getByRole('textbox', { name: /^Object \d$/ })
    await field.fill('Mine')
    await field.press('Enter')
    await expect.poll(() => page.evaluate((id) => window.__hew_test!.getNodeName('instance', id), ids[1])).toBe('Mine')
    await expectNoNotice(page)
  })
})

// --------------------------------------------------------------------- paint

test.describe('paint notice', () => {
  for (const [label, modifiers, selected] of [
    ['plain', [], false],
    ['selected', [], true],
    ['ctrl', ['Control'], false],
  ] as const) {
    test(`${label}_click_on_a_copy_at_top_level_colors_one_copy_and_says_nothing`, async ({ page }) => {
      const { ids } = await fourCopies(page)
      const red = await material(page)
      if (selected) await page.evaluate((id) => window.__hew_test!.selectNodes([{ kind: 'instance', id }]), ids[1])
      await paintWith(page)
      await clickWorld(page, top(1), ...modifiers)
      expect(await ownMaterials(page, ids)).toEqual([null, red, null, null])
      await expectNoNotice(page)
      expect((await counts(page)).paint).toBe(0)
    })
  }

  for (const [label, modifiers, selected] of [
    ['face', [], false],
    ['fill', ['Control'], false],
    ['selected_click', [], true],
    ['object_replace', ['Control', 'Shift'], false],
  ] as const) {
    test(`${label}_paint_inside_a_copy_says_all_four_and_undo_takes_it_back`, async ({ page }) => {
      await fourCopies(page)
      await material(page)
      await enter(page, 1)
      expect(await session(page)).not.toBeNull()
      if (selected) {
        const object = await page.evaluate((w) => window.__hew_test!.pickFace([w[0], w[1], 20], [0, 0, -1])!.object, top(1))
        await page.evaluate((o) => window.__hew_test!.selectObjects([o]), object)
      }
      await paintWith(page)
      const before = await hash(page)
      const d = await depth(page)
      await clickWorld(page, top(1), ...modifiers)
      expect(await hash(page)).not.toBe(before)
      await action(page, PAINTED, 'Undo').click()
      await expectClosed(page)
      expect(await hash(page)).toBe(before)
      expect(await depth(page)).toBe(d)
      expect(await session(page)).not.toBeNull()
    })
  }

  test('ctrl_shift_on_an_unpainted_copy_paints_only_that_copy_as_one_undo_step', async ({ page }) => {
    const { ids } = await fourCopies(page)
    const red = await material(page)
    await paintWith(page)
    const before = await hash(page)
    const d = await depth(page)
    await clickWorld(page, top(1), 'Control', 'Shift')
    await expect.poll(() => ownMaterials(page, ids)).toEqual([null, red, null, null])
    expect(await faceAt(page, top(1))).toBeNull()
    expect(await faceAt(page, top(2))).toBeNull()
    await expectNoNotice(page)
    expect((await counts(page)).paint).toBe(0)
    expect(await depth(page)).toBe(d + 1)
    await undoKey(page)
    expect(await hash(page)).toBe(before)
  })

  test('ctrl_shift_replacing_a_real_color_offers_undo', async ({ page }) => {
    await fourCopies(page)
    await material(page)
    await colorTheCopies(page)
    await paintWith(page)
    const before = await hash(page)
    await clickWorld(page, top(1), 'Control', 'Shift')
    expect(await hash(page)).not.toBe(before)
    await expect(toast(page, PAINTED)).toBeVisible()
    await expect(action(page, PAINTED, 'Only this one')).toHaveCount(0)
    await action(page, PAINTED, 'Undo').click()
    expect(await hash(page)).toBe(before)
  })

  /** Four linked copies of a group of two solids. */
  async function fourPairs(page: Page): Promise<Legs> {
    await boot(page)
    await page.evaluate(() => {
      const h = window.__hew_test!
      const a = h.drawBox([0, 0, 0], [2, 2, 0], 1)
      const b = h.drawBox([0, 2.5, 0], [2, 3.5, 0], 1)
      const g = h.groupNodes([
        { kind: 'object', id: a },
        { kind: 'object', id: b },
      ])
      h.selectNodes([{ kind: 'group', id: g }])
    })
    return copyThrice(page)
  }

  test('ctrl_shift_on_copies_of_a_two_solid_group_offers_undo', async ({ page }) => {
    await fourPairs(page)
    await material(page)
    await colorTheCopies(page)
    await paintWith(page)
    const before = await hash(page)
    await clickWorld(page, top(1), 'Control', 'Shift')
    expect(await hash(page)).not.toBe(before)
    await expect(action(page, PAINTED, 'Undo')).toBeVisible()
    await expect(action(page, PAINTED, 'Only this one')).toHaveCount(0)
    await action(page, PAINTED, 'Undo').click()
    expect(await hash(page)).toBe(before)
  })

  test('ctrl_shift_on_an_unpainted_copy_of_a_two_solid_group_colors_only_that_copy', async ({ page }) => {
    const { ids } = await fourPairs(page)
    const red = await material(page)
    await paintWith(page)
    const before = await hash(page)
    await clickWorld(page, top(1), 'Control', 'Shift')
    await expect.poll(() => ownMaterials(page, ids)).toEqual([null, red, null, null])
    expect(await faceAt(page, top(2))).toBeNull()
    await expectNoNotice(page)
    await undoKey(page)
    expect(await hash(page)).toBe(before)
  })

  for (const inside of [false, true]) {
    test(`shift_click_replace_in_document_${inside ? 'inside_a_copy' : 'at_top_level'}_says_nothing`, async ({ page }) => {
      await fourCopies(page)
      await material(page)
      if (inside) await enter(page, 1)
      await paintWith(page)
      const d = await depth(page)
      await clickWorld(page, top(1), 'Shift')
      expect(await depth(page)).toBe(d + 1)
      await expectNoNotice(page)
      expect((await counts(page)).paint).toBe(0)
    })
  }

  test('painting_an_unrelated_solid_while_inside_a_copy_says_nothing', async ({ page }) => {
    await fourCopies(page)
    await material(page)
    await page.evaluate(() => window.__hew_test!.drawBox([0, -4, 0], [2, -2, 0], 1))
    await enter(page, 1)
    await paintWith(page)
    const d = await depth(page)
    await clickWorld(page, [1, -3, 1])
    expect(await depth(page)).toBe(d + 1)
    await expectNoNotice(page)
  })

  test('painting_inside_an_unevenly_scaled_copy_says_nothing', async ({ page }) => {
    await fourCopies(page)
    await material(page)
    await scaleCopy(page, 1, [1, 1, 1.5])
    await enter(page, 1, 1.5)
    expect(await session(page)).toBeNull()
    await paintWith(page)
    const d = await depth(page)
    await clickWorld(page, top(1, 1.5))
    expect(await depth(page)).toBe(d + 1)
    await expectNoNotice(page)
  })

  test('a_paint_that_changes_nothing_says_nothing_and_counts_nothing', async ({ page }) => {
    await fourCopies(page)
    await material(page)
    await enter(page, 1)
    await paintWith(page)
    await clickWorld(page, top(1))
    await expect(toast(page, PAINTED)).toBeVisible()
    const d = await depth(page)
    // Replacing the face's color with the color it already has.
    await clickWorld(page, top(1), 'Control', 'Shift')
    expect(await depth(page)).toBe(d)
    expect((await counts(page)).paint).toBe(1)
  })

  test('a_material_edit_says_nothing', async ({ page }) => {
    await fourCopies(page)
    const red = await material(page)
    await page.evaluate((m) => window.__hew_test!.renameMaterial(m, 'Renamed Red'), red)
    await expectNoNotice(page)
  })
})

// --------------------------------------------------------------------- shape

test.describe('shape notice', () => {
  test('push_pull_on_a_copy_with_a_scaled_sibling_says_so_and_undo_takes_it_back', async ({ page }) => {
    await fourCopies(page)
    await scaleCopy(page, 3, [1.5, 1.5, 1.5])
    const before = await hash(page)
    const d = await depth(page)
    await pushTop(page, top(1))
    expect(await heightAt(page, top(1))).toBeCloseTo(1.5, 5)
    await action(page, SHAPED, 'Undo').click()
    await expectClosed(page)
    expect(await hash(page)).toBe(before)
    expect(await depth(page)).toBe(d)
    expect((await counts(page)).shape).toBe(1)
  })

  test('push_pull_inside_a_copy_with_a_scaled_sibling_says_so_and_undo_takes_it_back', async ({ page }) => {
    await fourCopies(page)
    await scaleCopy(page, 3, [1.5, 1.5, 1.5])
    await enter(page, 1)
    expect(await session(page)).not.toBeNull()
    const before = await hash(page)
    const d = await depth(page)
    await pushTop(page, top(1))
    await action(page, SHAPED, 'Undo').click()
    await expectClosed(page)
    expect(await hash(page)).toBe(before)
    expect(await depth(page)).toBe(d)
  })

  test('drawing_on_a_face_inside_an_unevenly_scaled_copy_counts_the_differently_scaled_ones', async ({ page }) => {
    await fourCopies(page)
    await scaleCopy(page, 1, [1, 1, 1.5])
    await enter(page, 1, 1.5)
    expect(await session(page)).toBeNull()
    const d = await depth(page)
    await page.keyboard.press('r')
    await clickWorld(page, [4.5, 0.5, 1.5])
    await clickWorld(page, [5.5, 1.5, 1.5])
    expect(await depth(page)).toBeGreaterThan(d)
    await expect(toast(page, 'This also changed 3 copies, 3 of them a different size.')).toBeVisible()
  })

  test('editing_the_only_scaled_copy_calls_the_others_a_different_size', async ({ page }) => {
    await fourCopies(page)
    await scaleCopy(page, 3, [2, 2, 2])
    await pushTop(page, top(3, 2))
    await expect(toast(page, 'This also changed 3 copies, 3 of them a different size.')).toBeVisible()
  })

  test('retyping_the_distance_keeps_the_notice_and_counts_once', async ({ page }, testInfo) => {
    await fourCopies(page)
    const notices = await watchNotices(page, testInfo)
    await scaleCopy(page, 3, [1.5, 1.5, 1.5])
    const before = await hash(page)
    await pushTop(page, top(1))
    await expect(toast(page, SHAPED)).toBeVisible()
    for (const distance of ['0.8', '1']) {
      await page.keyboard.type(distance)
      await page.keyboard.press('Enter')
      await page.waitForTimeout(200)
      await expect(toast(page, SHAPED)).toHaveCount(1)
    }
    expect(await heightAt(page, top(1))).toBeCloseTo(2, 5)
    expect((await counts(page)).shape).toBe(1)
    notices.note('clicking Undo')
    await notices.guard(() => action(page, SHAPED, 'Undo').click({ timeout: 10_000 }))
    expect(await hash(page)).toBe(before)
  })

  test('the_third_notice_survives_a_retype', async ({ page }) => {
    await fourCopies(page, { shape: 2 })
    await scaleCopy(page, 3, [1.5, 1.5, 1.5])
    await pushTop(page, top(1))
    await expect(toast(page, SHAPED)).toBeVisible()
    await page.keyboard.type('0.8')
    await page.keyboard.press('Enter')
    await page.waitForTimeout(200)
    await expect(toast(page, SHAPED)).toHaveCount(1)
    expect((await counts(page)).shape).toBe(3)
  })

  test('push_pull_with_no_differently_scaled_copy_says_nothing', async ({ page }) => {
    await fourCopies(page)
    await pushTop(page, top(1))
    expect(await heightAt(page, top(2))).toBeCloseTo(1.5, 5)
    await expectNoNotice(page)
    expect((await counts(page)).shape).toBe(0)
  })

  test('paint_inside_a_copy_with_a_scaled_sibling_is_a_paint_notice_only', async ({ page }) => {
    await fourCopies(page)
    await material(page)
    await scaleCopy(page, 3, [1.5, 1.5, 1.5])
    await enter(page, 1)
    await paintWith(page)
    await clickWorld(page, top(1))
    await expect(toast(page, PAINTED)).toBeVisible()
    await expect(toast(page, 'This also changed')).toHaveCount(0)
    expect(await counts(page)).toEqual({ ...ZERO, paint: 1 })
  })
})

// ------------------------------------------------------------- not the person

test.describe('edits by the API', () => {
  const call = async (page: Page, method: string, params: unknown) => {
    const reply = await page.evaluate(([m, p]) => window.__hew_test!.apiDispatch({ method: m as string, params: p }), [method, params])
    expect(reply.error).toBeUndefined()
    return reply.result
  }

  test('an_api_push_pull_inside_a_copy_says_nothing_and_the_next_paint_is_only_a_paint', async ({ page }) => {
    await fourCopies(page)
    await material(page)
    await scaleCopy(page, 3, [1.5, 1.5, 1.5])
    await enter(page, 1)
    const d = await depth(page)
    const hit = (await call(page, 'hew.query.raycast', { origin: [5, 1, 20], dir: [0, 0, -1] })) as { hit?: { face?: unknown }; face?: unknown }
    await call(page, 'hew.solid.push_pull', { face: hit.hit?.face ?? hit.face, distance: 0.5 })
    await page.waitForTimeout(200)
    expect(await depth(page)).toBe(d + 1)
    await expectNoNotice(page)
    expect(await counts(page)).toEqual(ZERO)
    await paintWith(page)
    await clickWorld(page, top(1, 1.5))
    await expect(toast(page, PAINTED)).toBeVisible()
    await expect(toast(page, 'This also changed')).toHaveCount(0)
  })

  test('api_rename_and_replace_say_nothing', async ({ page }) => {
    await fourCopies(page)
    const d = await depth(page)
    const list = (await call(page, 'hew.query.occurrences', { kinds: ['instance'] })) as { occurrences: { id: string }[] }
    await call(page, 'hew.entity.rename', { id: list.occurrences[0].id, name: 'By API' })
    const created = (await call(page, 'hew.material.create', { name: 'Api Red', color: [220, 40, 40, 255] })) as { results: { material: string }[] }
    await call(page, 'hew.material.replace', { from: null, to: created.results[0].material })
    await page.waitForTimeout(200)
    expect(await depth(page)).toBeGreaterThan(d)
    await expectNoNotice(page)
    expect(await counts(page)).toEqual(ZERO)
  })
})

// ------------------------------------------------------------ closing events

test.describe('the notice closes', () => {
  async function renamed(page: Page): Promise<Legs> {
    const legs = await fourCopies(page)
    await renameRow(page, 0, 'Leg')
    await expect(action(page, RENAMED, 'Only this one')).toBeVisible()
    return legs
  }

  test('on_a_later_edit', async ({ page }) => {
    await renamed(page)
    await page.evaluate(() => window.__hew_test!.drawBox([0, -4, 0], [2, -2, 0], 1))
    await expectClosed(page)
  })

  test('on_undo_and_redo_does_not_bring_it_back', async ({ page }) => {
    await renamed(page)
    await undoKey(page)
    await expectClosed(page)
    await page.keyboard.press('ControlOrMeta+Shift+z')
    await page.waitForTimeout(200)
    expect(await rowLabels(page)).toContain('Leg')
    await expectNoNotice(page)
    expect((await counts(page)).rename).toBe(1)
  })

  test('on_entering_a_copy', async ({ page }) => {
    await renamed(page)
    await enter(page, 1)
    expect(await session(page)).not.toBeNull()
    await expectClosed(page)
  })

  test('on_deleting_the_copy', async ({ page }) => {
    const { ids } = await renamed(page)
    await page.evaluate((id) => window.__hew_test!.selectNodes([{ kind: 'instance', id }]), ids[0])
    await page.keyboard.press('Delete')
    await expectClosed(page)
  })

  test('on_a_new_document', async ({ page }) => {
    await renamed(page)
    await page.getByRole('button', { name: /^file$/i }).click()
    await page.getByText('New', { exact: true }).first().dispatchEvent('mousedown')
    const discard = page.getByRole('button', { name: /discard|don.t save/i })
    if (await discard.isVisible().catch(() => false)) await discard.click()
    await expect.poll(() => page.evaluate(() => window.__hew_test!.getObjectCount())).toBe(0)
    await expectClosed(page)
  })

  test('when_a_second_notice_replaces_it', async ({ page }) => {
    await renamed(page)
    await renameRow(page, 0, 'Post')
    await expect(toast(page, ANY_NOTICE)).toHaveCount(1)
    expect((await counts(page)).rename).toBe(2)
  })

  test('when_the_switch_is_turned_off', async ({ page }) => {
    await renamed(page)
    await (await openEditingSettings(page)).uncheck()
    await expectClosed(page)
  })

  test('but_not_when_only_the_view_changes', async ({ page }) => {
    await renamed(page)
    await page.evaluate((cam) => window.__hew_test!.setCamera(cam), { ...CAMERA, position: [13, -12, 12] as Vec3 })
    await page.waitForTimeout(250)
    await expect(action(page, RENAMED, 'Only this one')).toBeVisible()
  })
})

// ------------------------------------------------- counting, limit, switch

test.describe('counts and the switch', () => {
  test('each_kind_shows_three_times_then_stays_quiet_and_is_remembered', async ({ page }) => {
    await fourCopies(page)
    for (const [n, name] of ['A', 'B', 'C'].entries()) {
      await renameRow(page, 0, name)
      await expect(toast(page, RENAMED)).toBeVisible()
      expect((await counts(page)).rename).toBe(n + 1)
    }
    await renameRow(page, 0, 'D')
    await expectNoNotice(page)
    expect((await counts(page)).rename).toBe(3)
    // Another kind still has its own three.
    await material(page)
    await colorTheCopies(page)
    await paintWith(page)
    await clickWorld(page, top(1), 'Control', 'Shift')
    await expect(toast(page, PAINTED)).toBeVisible()
    await page.reload()
    await page.waitForFunction(() => window.__hew_test?.isReady() === true, null, { timeout: 15_000 })
    expect(await counts(page)).toEqual({ ...ZERO, rename: 3, paint: 1 })
  })

  test('a_kind_already_at_three_stays_quiet_after_a_restart', async ({ page }) => {
    await fourCopies(page, { paint: 3 })
    await material(page)
    await colorTheCopies(page)
    await paintWith(page)
    const before = await hash(page)
    await clickWorld(page, top(1), 'Control', 'Shift')
    await expect.poll(() => hash(page)).not.toBe(before)
    await expectNoNotice(page)
    expect((await counts(page)).paint).toBe(3)
  })

  test('switched_off_nothing_shows_and_nothing_counts', async ({ page }) => {
    await fourCopies(page, { on: false })
    await renameRow(page, 0, 'Leg')
    await expectNoNotice(page)
    await material(page)
    await colorTheCopies(page)
    await paintWith(page)
    const before = await hash(page)
    await clickWorld(page, top(1), 'Control', 'Shift')
    await expect.poll(() => hash(page)).not.toBe(before)
    await expectNoNotice(page)
    await scaleCopy(page, 3, [1.5, 1.5, 1.5])
    await pushTop(page, top(1))
    await expectNoNotice(page)
    expect(await counts(page)).toEqual({ ...ZERO, on: false })
  })

  test('the_editing_switch_is_on_by_default_and_turning_it_back_on_resets_the_counts', async ({ page }) => {
    await fourCopies(page, { rename: 3, paint: 2, shape: 1 })
    const box = await openEditingSettings(page)
    await expect(box).toBeChecked()
    await box.uncheck()
    await expect.poll(async () => (await counts(page)).on).toBe(false)
    await box.check()
    await expect.poll(() => counts(page)).toEqual(ZERO)
    await page.keyboard.press('Escape')
    await renameRow(page, 0, 'Leg')
    await expect(toast(page, RENAMED)).toBeVisible()
  })

  test('the_switch_and_counts_reach_an_already_open_window', async ({ page, context }) => {
    await fourCopies(page)
    const other = await context.newPage()
    await other.goto('/')
    const box = await openEditingSettings(other)
    await expect(box).toBeChecked()
    await page.bringToFront()
    await renameRow(page, 0, 'Leg')
    await expect(toast(page, RENAMED)).toBeVisible()
    await box.uncheck()
    // The first window's notice closes and it says nothing from now on.
    await expectClosed(page)
    await page.bringToFront()
    await renameRow(page, 0, 'Post')
    await expectNoNotice(page)
    await other.bringToFront()
    await box.check()
    await page.bringToFront()
    await renameRow(page, 0, 'Rail')
    await expect(toast(page, RENAMED)).toBeVisible()
    expect((await counts(page)).rename).toBe(1)
  })
})

// ------------------------------------------------- only an edit the person made

interface KernelProbe {
  /** Kernel mesh builds (`object_mesh`) since boot. */
  meshes: number
  /** `meshes` as it stood when the last face paint was written. */
  atPaint: number | null
  /** Refuse the Push/Pull commit this many commits from now (1: the next). */
  refuseIn: number
}

/**
 * Stand between the app and the kernel's WASM exports, to count mesh builds
 * and to refuse one Push/Pull commit; it also notes the count at a face paint. Call before the page boots.
 */
async function probeKernel(page: Page): Promise<void> {
  await page.addInitScript(() => {
    const probe = { meshes: 0, atPaint: null as number | null, refuseIn: 0 }
    ;(window as unknown as { __kernel_probe: typeof probe }).__kernel_probe = probe
    const wrap = (source: WebAssembly.WebAssemblyInstantiatedSource) => {
      const exports: Record<string, unknown> = {}
      for (const [name, value] of Object.entries(source.instance.exports)) {
        if (name === 'scene_object_mesh') {
          exports[name] = (...args: unknown[]) => {
            probe.meshes++
            return (value as (...a: unknown[]) => unknown)(...args)
          }
        } else if (name === 'scene_paint_logical_face') {
          exports[name] = (...args: unknown[]) => {
            probe.atPaint = probe.meshes
            return (value as (...a: unknown[]) => unknown)(...args)
          }
        } else if (name === 'scene_push_pull' || name === 'scene_push_pull_in_component') {
          exports[name] = (...args: unknown[]) => {
            if (probe.refuseIn > 0 && --probe.refuseIn === 0) throw new Error('refused by the test')
            return (value as (...a: unknown[]) => unknown)(...args)
          }
        } else {
          exports[name] = value
        }
      }
      return { module: source.module, instance: { exports } }
    }
    const streaming = WebAssembly.instantiateStreaming.bind(WebAssembly)
    const buffered = WebAssembly.instantiate.bind(WebAssembly) as (
      ...a: unknown[]
    ) => Promise<WebAssembly.WebAssemblyInstantiatedSource | WebAssembly.Instance>
    WebAssembly.instantiateStreaming = (async (...args: Parameters<typeof streaming>) =>
      wrap(await streaming(...args))) as typeof WebAssembly.instantiateStreaming
    WebAssembly.instantiate = (async (...args: unknown[]) => {
      const made = await buffered(...args)
      return 'instance' in made ? wrap(made) : made
    }) as typeof WebAssembly.instantiate
  })
}

const meshes = (page: Page) =>
  page.evaluate(() => (window as unknown as { __kernel_probe: KernelProbe }).__kernel_probe.meshes)

const api = async (page: Page, method: string, params: unknown) => {
  const reply = await page.evaluate(([m, p]) => window.__hew_test!.apiDispatch({ method: m as string, params: p }), [method, params])
  expect(reply.error).toBeUndefined()
  await page.waitForTimeout(250)
  return reply.result
}

/** The API id of the copy whose bounds cover x. */
async function occurrenceAt(page: Page, x: number): Promise<string> {
  return page.evaluate((x) => {
    const h = window.__hew_test!
    const call = (method: string, params: unknown) => h.apiDispatch({ method, params })
    const list = (call('hew.query.occurrences', { kinds: ['instance'] }).result as { occurrences: { id: string }[] }).occurrences
    for (const o of list) {
      const e = JSON.stringify(call('hew.query.entity', { id: o.id }).result)
      const lo = /"min":\[(-?[0-9.e+-]+)/.exec(e)
      const hi = /"max":\[(-?[0-9.e+-]+)/.exec(e)
      if (lo !== null && hi !== null && Number(lo[1]) <= x && Number(hi[1]) >= x) return o.id
    }
    throw new Error(`no occurrence at x ${x}`)
  }, x)
}

/** Four copies, the last one scaled evenly, with copy 0 entered. */
async function insideACopyWithAScaledSibling(page: Page, seed?: Partial<Counts>): Promise<Legs> {
  const legs = await fourCopies(page, seed)
  await scaleCopy(page, 3, [1.5, 1.5, 1.5])
  await enter(page, 0)
  expect(await session(page)).toBe(legs.ids[0])
  return legs
}

test.describe('switching and stepping are not edits', () => {
  test('entering_a_sibling_from_its_outliner_row_says_nothing_and_counts_nothing', async ({ page }) => {
    const { ids } = await insideACopyWithAScaledSibling(page)
    const d = await depth(page)
    const rows = page.getByTestId('outliner-row-label')
    let switched = false
    for (let i = 0; i < (await rows.count()) && !switched; i++) {
      await rows.nth(i).dblclick()
      await page.waitForTimeout(250)
      const open = await session(page)
      switched = open !== null && open !== ids[0]
    }
    expect(switched).toBe(true)
    await expectNoNotice(page)
    expect((await counts(page)).shape).toBe(0)
    // Leaving one copy's session and entering the next are two history steps.
    expect(await depth(page)).toBe(d + 2)
  })

  test('entering_a_sibling_by_the_api_says_nothing_and_counts_nothing', async ({ page }) => {
    const { ids } = await insideACopyWithAScaledSibling(page)
    await api(page, 'hew.view.enter', { id: await occurrenceAt(page, 5) })
    expect(await session(page)).toBe(ids[1])
    await expectNoNotice(page)
    expect((await counts(page)).shape).toBe(0)
  })

  for (const redo of [false, true]) {
    test(`an_api_${redo ? 'redo' : 'undo'}_inside_a_copy_says_nothing_and_counts_nothing`, async ({ page }) => {
      await insideACopyWithAScaledSibling(page)
      await pushTop(page, top(0), '0.5')
      await pushTop(page, top(0, 1.5), '0.25')
      await expect(toast(page, SHAPED)).toBeVisible()
      if (redo) {
        // Step back by hand, which is silent, so the API has a redo to run.
        await page.keyboard.press('Space')
        await undoKey(page)
        await expectClosed(page)
      }
      const shown = (await counts(page)).shape
      const before = await hash(page)
      await api(page, redo ? 'hew.history.redo' : 'hew.history.undo', {})
      expect(await hash(page)).not.toBe(before)
      // The notice for the person's own push closes, and none replaces it.
      await expectClosed(page)
      expect((await counts(page)).shape).toBe(shown)
    })
  }
})

// -------------------------------------------------------------------- retypes

test.describe('the notice through a retype', () => {
  test('a_refused_retype_leaves_a_notice_whose_undo_still_works', async ({ page }) => {
    await probeKernel(page)
    await fourCopies(page)
    await scaleCopy(page, 3, [1.5, 1.5, 1.5])
    const before = await hash(page)
    const d = await depth(page)
    await pushTop(page, top(1))
    await expect(toast(page, SHAPED)).toBeVisible()
    const pushed = await heightAt(page, top(1))
    await page.evaluate(() => {
      ;(window as unknown as { __kernel_probe: KernelProbe }).__kernel_probe.refuseIn = 1
    })
    await page.keyboard.type('0.8')
    await page.keyboard.press('Enter')
    await page.waitForTimeout(250)
    // The first distance stands.
    expect(await heightAt(page, top(1))).toBeCloseTo(pushed, 5)
    expect(await depth(page)).toBe(d + 1)
    await expect(toast(page, SHAPED)).toHaveCount(1)
    await action(page, SHAPED, 'Undo').click()
    await expect.poll(() => hash(page)).toBe(before)
  })

  test('retyping_a_scale_to_one_shows_no_second_notice_and_counts_once', async ({ page }) => {
    await insideACopyWithAScaledSibling(page)
    // An earlier edit, so a stray Undo has something of the person's to take.
    await pushTop(page, top(0))
    await expect(toast(page, SHAPED)).toBeVisible()
    const before = await hash(page)
    const d = await depth(page)
    await page.keyboard.press('Space')
    const object = await page.evaluate((w) => window.__hew_test!.pickFace([w[0], w[1], 20], [0, 0, -1])!.object, top(0))
    await page.evaluate((o) => window.__hew_test!.selectObjects([o]), object)
    await page.keyboard.press('s')
    await page.locator('text=Drag a grip').first().waitFor({ timeout: 5000 })
    await clickWorld(page, top(0, 1.5))
    await page.keyboard.type('2')
    await page.keyboard.press('Enter')
    await page.waitForTimeout(250)
    expect(await depth(page)).toBe(d + 1)
    await expect(toast(page, SHAPED)).toBeVisible()
    expect((await counts(page)).shape).toBe(2)
    await page.keyboard.type('1')
    await page.keyboard.press('Enter')
    await page.waitForTimeout(250)
    expect(await hash(page)).toBe(before)
    expect(await depth(page)).toBe(d)
    await expectClosed(page)
    expect((await counts(page)).shape).toBeLessThanOrEqual(2)
  })
})

// ----------------------------------------------- no work when nothing can show

/**
 * The shape watcher and the paint check both read whole meshes. When no notice
 * can follow, neither may read one: a rename costs what it costs with the
 * notices switched off, and a paint reads nothing before it writes.
 */
test.describe('no mesh work when no notice can follow', () => {
  /** Mesh builds `edit` costs inside copy 0, in a fresh page. */
  async function cost(
    page: Page,
    seed: Partial<Counts>,
    scaled: boolean,
    edit: (page: Page) => Promise<void>,
    first?: (page: Page) => Promise<void>,
  ): Promise<number> {
    const own = await page.context().browser()!.newContext({ ...test.info().project.use })
    const fresh = await own.newPage()
    try {
      await probeKernel(fresh)
      await fourCopies(fresh, seed)
      if (scaled) await scaleCopy(fresh, 3, [1.5, 1.5, 1.5])
      await enter(fresh, 0)
      await first?.(fresh)
      await fresh.waitForTimeout(300)
      const start = await meshes(fresh)
      await edit(fresh)
      await fresh.waitForTimeout(300)
      return (await meshes(fresh)) - start
    } finally {
      await own.close()
    }
  }

  const rename = async (page: Page) => {
    const d = await depth(page)
    await api(page, 'hew.entity.rename', { id: await occurrenceAt(page, 9), name: 'Leg' })
    expect(await depth(page)).toBe(d + 1)
  }

  test('a_rename_builds_no_meshes_for_the_watcher', async ({ page }) => {
    const quiet = await cost(page, { on: false }, true, rename)
    const watched = await cost(page, {}, true, rename)
    expect(watched).toBe(quiet)
  })

  test('a_rename_after_the_third_shape_notice_builds_no_meshes_for_the_watcher', async ({ page }) => {
    const push = (p: Page) => pushTop(p, top(0))
    const quiet = await cost(page, { on: false }, true, rename, push)
    const spent = await cost(page, { shape: 2 }, true, rename, push)
    expect(spent).toBe(quiet)
  })

  // The redraw after a paint reads meshes too, so this counts only what is
  // read before the paint is written: the check's "before" picture.
  for (const [name, seed] of [
    ['switched_off', { on: false }],
    ['after_the_third_paint_notice', { paint: 3 }],
  ] as const) {
    test(`a_paint_${name}_reads_no_meshes_before_it_writes`, async ({ page }) => {
      await probeKernel(page)
      await fourCopies(page, seed)
      await material(page)
      await enter(page, 0)
      await paintWith(page)
      await moveToWorld(page, top(0))
      const start = await meshes(page)
      const before = await hash(page)
      await clickWorld(page, top(0))
      expect(await hash(page)).not.toBe(before)
      const atWrite = await page.evaluate(() => (window as unknown as { __kernel_probe: KernelProbe }).__kernel_probe.atPaint)
      expect(atWrite).not.toBeNull()
      expect(atWrite! - start).toBe(0)
    })
  }
})
