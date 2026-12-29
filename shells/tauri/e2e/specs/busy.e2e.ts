/**
 * Desktop: a plugin command holds the document (docs/agents/PLUGINS.md
 * "Compounds"; docs/design/lost-actions.md section 9). While it runs, what
 * would change the document is disabled with the reason, a key or click that
 * would change it does nothing at once and pulses the notice (no hold, no
 * queue), and Cancel puts everything back. Wiring proof for the real WebKitGTK
 * window: the kernel and bridge halves have their own suites.
 *
 * Rows of section 9 covered here: 1, 6, 8, 17 (the harness holds the
 * document, as a plugin command would), and 13, 15 and 18 (the hold plugin,
 * which the run seeds into a throwaway plugin folder). Row 14 is the maintainer's Mac check.
 *
 * Departures, all because WebDriver cannot reach the OS: the file manager's
 * drag (rows 13 and 18) is the shell's own drag-drop and open-path events,
 * emitted from the page, which the app's listeners receive as they receive
 * the shell's.
 */

import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { enableHoldPlugin, releaseHold, startHold } from '../helpers/holdPlugin'

export {}

type Vec3 = [number, number, number]

interface HarnessSlice {
  isReady(): boolean
  setCamera(pose: { position: Vec3; target: Vec3; up?: Vec3; fovDeg?: number }): void
  drawBox(p0: Vec3, p1: Vec3, height: number): string
  getObjectCount(): number
  getStateHash(): string
  beginCompound(label: string): number
  isBusy(): boolean
}

// A local window type rather than a global augmentation: each spec keeps its
// own slice, and two augmentations of `Window.__hew_test` would conflict.
type HarnessWindow = Window & { __hew_test?: HarnessSlice }

const BUSY_REASON = /Waiting for .+ to finish/
/** A `.hew` file the app can open, read by the shell from its path. */
const FIXTURE_HEW = resolve(dirname(fileURLToPath(import.meta.url)), '../../../../app/e2e/fixtures/filleted-box.hew')

async function ready(): Promise<void> {
  await browser.waitUntil(
    async () => (await browser.execute(() => (window as HarnessWindow).__hew_test?.isReady() === true)) === true,
    { timeout: 30_000, timeoutMsg: 'harness/kernel never became ready' },
  )
}

/** The welcome screen is read once at startup and would sit over the
 *  viewport, so turn it off and reload before the first step. */
async function boot(): Promise<void> {
  await browser.setWindowSize(1280, 800)
  await browser.execute(() => localStorage.setItem('hew.settings.showWelcome', 'false'))
  await browser.refresh()
  await ready()
}

const notice = () => $('[data-testid="busy-notice"]')

/** Waits for the notice to leave the page. The page is asked, not the driver:
 *  WebKitWebDriver fails a lookup whose element is removed while it answers. */
async function noticeGone(timeout: number): Promise<void> {
  await browser.waitUntil(async () => browser.execute(() => document.querySelector('[data-testid="busy-notice"]') === null), {
    timeout,
    timeoutMsg: 'the busy notice never went away',
  })
}

/** How many times the notice has pulsed (its `data-pulse`). */
async function pulses(): Promise<number> {
  return Number((await (await notice()).getAttribute('data-pulse')) ?? '0')
}

async function expectPulseAfter(before: number, what: string): Promise<number> {
  await browser.waitUntil(async () => (await pulses()) > before, { timeout: 3_000, timeoutMsg: `${what} did not pulse the notice` })
  return pulses()
}

const objectCount = (): Promise<number> => browser.execute(() => (window as HarnessWindow).__hew_test!.getObjectCount())
const stateHash = (): Promise<string> => browser.execute(() => (window as HarnessWindow).__hew_test!.getStateHash())

interface RailRadio {
  name: string
  title: string
  disabled: boolean
  checked: boolean
}

/** Every tool on the rail: its name, its title (the reason while blocked) and whether it is disabled or active. */
async function railRadios(): Promise<RailRadio[]> {
  return browser.execute(() =>
    Array.from(document.querySelectorAll('[role="radio"]')).map((el) => ({
      name: el.getAttribute('aria-label') ?? el.textContent ?? '',
      title: el.getAttribute('title') ?? '',
      disabled: el.hasAttribute('disabled') || el.getAttribute('aria-disabled') === 'true',
      checked: el.getAttribute('aria-checked') === 'true',
    })),
  )
}

/** Emits one of the shell's own events from the page. */
async function emitShell(event: string, payload: unknown): Promise<void> {
  await browser.execute(
    async (e: string, p: unknown) => {
      const internals = (window as unknown as { __TAURI_INTERNALS__: { invoke(cmd: string, args: unknown): Promise<unknown> } }).__TAURI_INTERNALS__
      await internals.invoke('plugin:event|emit', { event: e, payload: p })
    },
    event,
    payload,
  )
}

describe('Hew desktop: a plugin command holds the document', () => {
  it('rows 1, 6, 8, 17: disabled with the reason, no hold and no queue, and Cancel frees the document', async () => {
    await boot()
    const before = await browser.execute(() => {
      const h = (window as HarnessWindow).__hew_test!
      h.setCamera({ position: [8, 6, 8], target: [1, 1, 1], up: [0, 0, 1], fovDeg: 45 })
      h.drawBox([0, 0, 0], [2, 2, 0], 2)
      return h.getStateHash()
    })

    await browser.execute(() => (window as HarnessWindow).__hew_test!.beginCompound('test'))
    expect(await browser.execute(() => (window as HarnessWindow).__hew_test!.isBusy())).toBe(true)

    // Row 1: the notice names the command and offers Cancel; the cursor waits.
    await (await notice()).waitForDisplayed({ timeout: 5_000 })
    expect(await (await notice()).getText()).toContain('test is working')
    expect(await (await (await notice()).$('button')).isDisplayed()).toBe(true)
    expect(await browser.execute(() => document.querySelectorAll('.viewport-busy').length)).toBe(1)

    // Row 6: a tool that would change the model is disabled with the reason.
    const rail = await railRadios()
    const pushPull = rail.find((r) => r.name === 'Push/Pull')
    expect(pushPull).toBeDefined()
    expect(pushPull!.disabled).toBe(true)
    expect(pushPull!.title).toMatch(BUSY_REASON)
    const toolBefore = rail.find((r) => r.checked)?.name

    // Row 8: a tool key, Undo by keyboard and a click in the viewport each do
    // nothing at once and pulse the notice. Nothing waits to run later.
    let pulse = await pulses()
    await browser.keys('r')
    pulse = await expectPulseAfter(pulse, 'the R key')
    await browser.keys(['Control', 'z'])
    pulse = await expectPulseAfter(pulse, 'Ctrl+Z')
    // The tape loupe adds a second canvas; three.js tags the renderer's.
    await (await $('canvas[data-engine]')).click()
    await expectPulseAfter(pulse, 'a click in the viewport')
    expect(await stateHash()).toBe(before)
    expect((await railRadios()).find((r) => r.checked)?.name).toBe(toolBefore)

    // Row 17: Cancel puts everything back, and nothing that was refused replays.
    await (await (await notice()).$('button')).click()
    await noticeGone(5_000)
    await browser.pause(600)
    expect(await browser.execute(() => document.querySelectorAll('.viewport-busy').length)).toBe(0)
    const after = await browser.execute(() => {
      const h = (window as HarnessWindow).__hew_test!
      const busy = h.isBusy()
      const hash = h.getStateHash()
      h.drawBox([4, 0, 0], [5, 1, 0], 1)
      return { busy, hash, objects: h.getObjectCount() }
    })
    expect(after.busy).toBe(false)
    expect(after.hash).toBe(before)
    expect(after.objects).toBe(2)
    const again = await railRadios()
    expect(again.find((r) => r.name === 'Push/Pull')!.disabled).toBe(false)
    expect(again.find((r) => r.checked)?.name).toBe(toolBefore)
  })

  it('row 13: a file dragged over the window during a hold shows the not-allowed cue; the drop opens nothing and pulses', async () => {
    await enableHoldPlugin()
    await startHold()
    await (await notice()).waitForDisplayed({ timeout: 10_000 })
    const count = await objectCount()
    const pulse = await pulses()
    const cue = (): Promise<string | null> =>
      browser.execute(() => document.querySelector('[data-drop-cue]')?.getAttribute('data-drop-cue') ?? null)
    expect(await cue()).toBeNull()

    await emitShell('tauri://drag-enter', { paths: [FIXTURE_HEW], position: { x: 400, y: 300 } })
    await browser.waitUntil(async () => (await cue()) === 'not-allowed', { timeout: 3_000, timeoutMsg: 'no not-allowed cue over the window' })
    await emitShell('tauri://drag-drop', { paths: [FIXTURE_HEW], position: { x: 400, y: 300 } })
    await expectPulseAfter(pulse, 'the drop')
    expect(await cue()).toBeNull()
    await browser.pause(500)
    expect(await objectCount()).toBe(count)
    expect(await browser.execute(() => document.querySelectorAll('[data-testid="toast"]').length)).toBe(0)
    await releaseHold()
    await noticeGone(10_000)
  })

  it('row 18: a file handed over from outside during a hold opens after the release', async () => {
    await boot()
    await enableHoldPlugin()
    await startHold()
    await (await notice()).waitForDisplayed({ timeout: 10_000 })
    expect(await objectCount()).toBe(0)

    // The file manager's open is approved by the shell before the app sees the
    // path. The Library's own "item path" command approves one the same way.
    const approved = await browser.execute(async () => {
      const internals = (window as unknown as { __TAURI_INTERNALS__: { invoke(cmd: string, args?: unknown): Promise<string> } }).__TAURI_INTERNALS__
      return internals.invoke('library_item_path', { name: 'Filleted Box.hew' })
    })
    await emitShell('menu-open-path', approved)
    await browser.pause(1_500)
    expect(await objectCount()).toBe(0)

    await releaseHold()
    await noticeGone(10_000)
    await browser.waitUntil(async () => (await objectCount()) > 0, { timeout: 15_000, timeoutMsg: 'the file did not open after the release' })
  })

  it('row 15: the Library window greys Insert with the reason during a hold', async () => {
    await boot()
    await enableHoldPlugin()
    const main = await browser.getWindowHandle()
    await browser.execute(async () => {
      const internals = (window as unknown as { __TAURI_INTERNALS__: { invoke(cmd: string, args?: unknown): Promise<unknown> } }).__TAURI_INTERNALS__
      await internals.invoke('open_library_window')
    })
    await browser.waitUntil(async () => (await browser.getWindowHandles()).length > 1, { timeout: 15_000, timeoutMsg: 'the Library window did not open' })
    const library = (await browser.getWindowHandles()).find((h) => h !== main)!

    await startHold()
    await (await notice()).waitForDisplayed({ timeout: 10_000 })

    await browser.switchToWindow(library)
    try {
      const all = await $('[role="tab"]*=All')
      await all.waitForExist({ timeout: 30_000 })
      await all.click()
      const card = await $('[data-filename="Filleted Box.hew"]')
      await card.waitForExist({ timeout: 30_000, timeoutMsg: 'the Library shows no item' })
      await card.click()
      await card.moveTo()
      const insert = await $('//button[normalize-space()="Insert"]')
      await insert.waitForExist({ timeout: 10_000 })
      await insert.moveTo()
      await browser.waitUntil(async () => !(await insert.isEnabled()), { timeout: 10_000, timeoutMsg: 'Insert stays enabled during the hold' })
      expect(await insert.getAttribute('title')).toMatch(BUSY_REASON)
    } finally {
      await browser.switchToWindow(main)
    }
    await releaseHold()
    await noticeGone(10_000)
  })
})
