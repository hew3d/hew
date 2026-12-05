import { test, expect, type Page } from '@playwright/test'
import {
  buildViewProjection,
  worldToPagePixel,
  type CameraParams,
} from './helpers/projectWorldToScreen'

/**
 * `hew.selection.get` is exact at any moment: asked right after the call or
 * the click that changed the selection, with no render in between, it answers
 * the new selection (docs/agents/HEW_API.md, "Selection and view state").
 *
 * "No wait" is literal here: the call that changes the selection and the
 * `selection.get` after it run inside ONE `page.evaluate`, so no React
 * render or effect can run between them. A `waitForTimeout` between the two
 * would hide what these cases are about. The waits that do appear are before
 * the call under test, to let the starting selection settle.
 *
 * A session entry (a group) answers `[]`: the entered node is the frame and
 * its own id does not resolve while the session is open.
 */

declare global {
  interface Window {
    __hew_test?: import('../src/test/harness').HewTestHarness
  }
}

type Reply = { result?: unknown; error?: { code: number; message: string; data?: Record<string, unknown> } }
type Call = [method: string, params?: Record<string, unknown>]
type Occ = { id: string; depth: number; members: { objects: string[]; groups: string[]; instances: string[] } }

async function ready(page: Page): Promise<void> {
  await page.goto('/')
  await page.waitForFunction(() => window.__hew_test?.isReady() === true, null, { timeout: 15_000 })
}

/** Dispatches `calls` back to back in one task and returns their replies. */
const run = (page: Page, ...calls: Call[]): Promise<Reply[]> =>
  page.evaluate(
    (list) => list.map(([method, params]) => window.__hew_test!.apiDispatch({ method, params: params ?? {} })),
    calls,
  ) as Promise<Reply[]>

const one = async (page: Page, method: string, params: Record<string, unknown> = {}): Promise<Reply> =>
  (await run(page, [method, params]))[0]

const settle = (page: Page): Promise<void> => page.waitForTimeout(400)

const idsOf = (reply: Reply): string[] => {
  expect(reply.error).toBeUndefined()
  return (reply.result as { ids: string[] }).ids
}

/** Runs `change`, then `selection.get` with no wait; both must succeed. */
async function thenGet(page: Page, change: Call): Promise<string[]> {
  const [changed, got] = await run(page, change, ['hew.selection.get'])
  expect(changed.error).toBeUndefined()
  return idsOf(got)
}

async function occurrences(page: Page, kind: 'object' | 'group' | 'instance'): Promise<Occ[]> {
  const reply = await one(page, 'hew.query.occurrences', { kinds: [kind] })
  return (reply.result as { occurrences: Occ[] }).occurrences
}

/** A lone box, and a group holding two more. */
async function boxes(page: Page): Promise<{ lone: string; group: string; member: string }> {
  await ready(page)
  await page.evaluate(() => {
    const h = window.__hew_test!
    h.drawBox([0, 0, 0], [1, 1, 0], 1)
    const b = h.drawBox([3, 0, 0], [4, 1, 0], 1)
    const c = h.drawBox([5, 0, 0], [6, 1, 0], 1)
    h.groupNodes([{ kind: 'object', id: b }, { kind: 'object', id: c }])
  })
  const group = (await occurrences(page, 'group'))[0]
  const member = group.members.objects[0]
  const lone = (await occurrences(page, 'object')).find((o) => !group.members.objects.includes(o.id))!.id
  return { lone, group: group.id, member }
}

/** An unevenly scaled component instance, which is entered in context. */
async function unevenInstance(page: Page): Promise<{ ins: string; obj: string; other: string }> {
  await ready(page)
  await page.evaluate(() => {
    const h = window.__hew_test!
    h.makeComponent([h.drawBox([0, 0, 0], [1, 1, 0], 1)])
    h.drawBox([3, 0, 0], [4, 1, 0], 1)
  })
  const other = (await occurrences(page, 'object')).find((o) => o.depth === 0)!.id
  const occ = (await occurrences(page, 'instance')).find((r) => r.depth === 0)!
  const scaled = await one(page, 'hew.entity.scale', { ids: [occ.id], anchor: [0, 0, 0], factors: [1, 1, 1.5] })
  expect(scaled.error).toBeUndefined()
  return { ins: occ.id, obj: occ.members.objects[0], other }
}

/** Selects `ids` and lets the window finish rendering them. */
async function preselect(page: Page, ids: string[]): Promise<void> {
  const set = await one(page, 'hew.selection.set', { ids })
  expect(set.error).toBeUndefined()
  await settle(page)
  expect(idsOf(await one(page, 'hew.selection.get'))).toEqual(ids)
}

test('selection.set, then selection.get', async ({ page }) => {
  const { lone } = await boxes(page)
  await settle(page)
  expect(await thenGet(page, ['hew.selection.set', { ids: [lone] }])).toEqual([lone])
})

test('selection.clear, then selection.get', async ({ page }) => {
  const { lone } = await boxes(page)
  await preselect(page, [lone])
  expect(await thenGet(page, ['hew.selection.clear'])).toEqual([])
})

test('two selection changes in one task compose', async ({ page }) => {
  const { lone, group } = await boxes(page)
  await settle(page)
  const [first, second, got] = await run(
    page,
    ['hew.selection.set', { ids: [lone] }],
    ['hew.selection.set', { ids: [group], mode: 'add' }],
    ['hew.selection.get'],
  )
  expect(first.error).toBeUndefined()
  expect(second.error).toBeUndefined()
  expect(idsOf(got)).toEqual([lone, group])
})

test('view.enter by id of an object selects it', async ({ page }) => {
  const { lone } = await boxes(page)
  await settle(page)
  expect(await thenGet(page, ['hew.view.enter', { id: lone }])).toEqual([lone])
})

test('view.enter by id of a group member selects it', async ({ page }) => {
  const { lone, member } = await boxes(page)
  await preselect(page, [lone])
  expect(await thenGet(page, ['hew.view.enter', { id: member }])).toEqual([member])
})

test('view.enter by path selects the last element', async ({ page }) => {
  const { ins, obj, other } = await unevenInstance(page)
  await preselect(page, [other])
  expect(await thenGet(page, ['hew.view.enter', { path: [ins, obj] }])).toEqual([obj])
})

test('view.enter inside a transact selects the target', async ({ page }) => {
  const { lone, group } = await boxes(page)
  await preselect(page, [group])
  const call: Call = ['hew.doc.transact', { commands: [{ method: 'hew.view.enter', params: { id: lone } }] }]
  expect(await thenGet(page, call)).toEqual([lone])
})

test('view.enter of a group opens a session and selects nothing', async ({ page }) => {
  const { lone, group } = await boxes(page)
  await preselect(page, [lone])
  expect(await thenGet(page, ['hew.view.enter', { id: group }])).toEqual([])
})

for (const method of ['hew.view.exit', 'hew.view.exit_all'] as const) {
  test(`${method} from an object context clears the selection`, async ({ page }) => {
    const { lone } = await boxes(page)
    expect((await one(page, 'hew.view.enter', { id: lone })).error).toBeUndefined()
    await settle(page)
    expect(idsOf(await one(page, 'hew.selection.get'))).toEqual([lone])
    expect(await thenGet(page, [method])).toEqual([])
  })

  test(`${method} from a group member's context clears the selection`, async ({ page }) => {
    const { member } = await boxes(page)
    expect((await one(page, 'hew.view.enter', { id: member })).error).toBeUndefined()
    await settle(page)
    expect(idsOf(await one(page, 'hew.selection.get'))).toEqual([member])
    expect(await thenGet(page, [method])).toEqual([])
  })

  test(`${method} inside a transact clears the selection`, async ({ page }) => {
    const { lone } = await boxes(page)
    expect((await one(page, 'hew.view.enter', { id: lone })).error).toBeUndefined()
    await settle(page)
    expect(idsOf(await one(page, 'hew.selection.get'))).toEqual([lone])
    expect(await thenGet(page, ['hew.doc.transact', { commands: [{ method, params: {} }] }])).toEqual([])
  })
}

/** Looks down on the lone box and returns the page pixel of its top face. */
async function aimAtLoneBox(page: Page): Promise<{ x: number; y: number }> {
  const camera: CameraParams = {
    position: { x: 8, y: -8, z: 8 },
    target: { x: 2, y: 0.5, z: 0.5 },
    up: { x: 0, y: 0, z: 1 },
    fovDeg: 60,
    near: 0.1,
    far: 1000,
  }
  await page.evaluate(
    (cam) =>
      window.__hew_test!.setCamera({
        position: [cam.position.x, cam.position.y, cam.position.z],
        target: [cam.target.x, cam.target.y, cam.target.z],
        up: [cam.up.x, cam.up.y, cam.up.z],
        fovDeg: cam.fovDeg,
      }),
    camera,
  )
  const box = (await page.locator('canvas').first().boundingBox())!
  const rect = { left: box.x, top: box.y, width: box.width, height: box.height }
  const vp = buildViewProjection(camera, rect.width / rect.height)
  return worldToPagePixel({ x: 0.5, y: 0.5, z: 1 }, vp, rect)!
}

test('a real mouse click, then selection.get', async ({ page }) => {
  const { lone } = await boxes(page)
  const at = await aimAtLoneBox(page)
  await page.keyboard.press('Space')
  await page.mouse.move(at.x, at.y)
  await settle(page)
  expect(idsOf(await one(page, 'hew.selection.get'))).toEqual([])
  await page.mouse.down()
  await page.mouse.up()
  expect(idsOf(await one(page, 'hew.selection.get'))).toEqual([lone])
})

// An aborted plugin command puts the earlier selection back: the window's own
// selection and the one the bus reads must end equal. The change made while
// the command holds the document comes from the window itself (the bus
// refuses the selection commands as busy).
for (const when of ['after the window rendered it', 'in the same task as the change'] as const) {
  test(`an abort ${when} restores the selection in the window and on the bus`, async ({ page }) => {
    const { lone } = await boxes(page)
    await preselect(page, [lone])
    const token = await page.evaluate(() => window.__hew_test!.beginCompound('Hold'))
    if (when === 'after the window rendered it') {
      await page.evaluate(() => window.__hew_test!.selectObjects([]))
      await settle(page)
      expect(await page.evaluate(() => window.__hew_test!.getSelection())).toEqual([])
    }
    const got = await page.evaluate(
      ([t, clearHere]) => {
        if (clearHere === 1) window.__hew_test!.selectObjects([])
        window.__hew_test!.abortCompound(t)
        return window.__hew_test!.apiDispatch({ method: 'hew.selection.get' })
      },
      [token, when === 'in the same task as the change' ? 1 : 0] as const,
    )
    expect(idsOf(got as Reply)).toEqual([lone])
    await settle(page)
    expect(idsOf(await one(page, 'hew.selection.get'))).toEqual([lone])
    const shown = await page.evaluate(() => window.__hew_test!.getSelection().map((s) => s.kind))
    expect(shown).toEqual(['object'])
  })
}
