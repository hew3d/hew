import { expect, test, type BrowserContext, type Page } from '@playwright/test'
import { startHandoffSender, type HandoffSender } from './helpers/handoffSender'

/**
 * The site handoff (docs/design/skpwright-site-support.md, D28 to D36; the H5 lines of section 8).
 *
 * A sender page on its own origin opens the app with `?handoff=1` and posts one file. The app
 * asks, then opens or declines it; the sender logs what the app answers. The sender runs on a
 * second port (127.0.0.1). The test build accepts local senders (D31), so the origin that is NOT
 * accepted is `[::1]`, on a loopback address the allowance does not match. Both the dev-server
 * shape and the production-shape build (VITE_HEW_TEST=1) serve this spec: see playwright.config.ts.
 */

interface LogEntry {
  origin: string
  hew: string | null
  type: string | null
  status: string | null
}

interface TestHarness {
  isReady(): boolean
  getObjectCount(): number
}

const SKP = 'box.skp'
const HEW = 'drawings.hew'
const STL = 'model.stl'
const HALF_SKP = 'box-half.skp'

const senders: HandoffSender[] = []

test.afterEach(async () => {
  await Promise.all(senders.splice(0).map((sender) => sender.close()))
})

async function startSender(appUrl: string, host?: '127.0.0.1' | '::1'): Promise<HandoffSender> {
  const sender = await startHandoffSender({ appUrl, host })
  senders.push(sender)
  return sender
}

/** Logs every message the sender page has received. */
async function senderLog(sender: Page): Promise<LogEntry[]> {
  return sender.evaluate(() => (window as unknown as { handoffLog: LogEntry[] }).handoffLog)
}

/** The messages that end a handoff: the file was received, or a result came back. */
async function handoffOutcome(sender: Page): Promise<string[]> {
  const log = await senderLog(sender)
  return log
    .filter((entry) => entry.type === 'received' || entry.type === 'result')
    .map((entry) => (entry.type === 'result' ? `result:${entry.status}` : 'received'))
}

/** Sender page opens the app tab with the chosen file, and the new tab is returned once it has booted. */
async function openFromSender(
  context: BrowserContext,
  sender: Page,
  file: string,
  shop = false,
): Promise<Page> {
  await sender.selectOption('#file', file)
  const popupPromise = context.waitForEvent('page')
  await sender.getByRole('button', { name: 'Open in Hew' }).click()
  const popup = await popupPromise
  await popup.waitForFunction(
    (useShop: boolean) => {
      const w = window as unknown as { __hew_test?: TestHarness; __hew_shop_test?: { isReady(): boolean } }
      return useShop ? w.__hew_shop_test?.isReady() === true : w.__hew_test?.isReady() === true
    },
    shop,
    { timeout: 20_000 },
  )
  return popup
}

/**
 * A handoff that ends without opening (declined, unsupported) must not leave the tab in a boot path
 * that shows the welcome screen or the crash-recovery offer. Wait a few seconds so a late boot step
 * has time to land, then assert neither is present.
 */
async function expectNoWelcomeOrRecovery(page: Page): Promise<void> {
  await page.waitForTimeout(4_000)
  await expect(page.getByRole('dialog', { name: /welcome to hew/i })).toHaveCount(0)
  await expect(page.getByRole('dialog', { name: /recover unsaved/i })).toHaveCount(0)
  await expect(page.locator('button', { hasText: 'Recover' })).toHaveCount(0)
}

/** Editor: the "Open this file?" confirmation. */
function confirmation(page: Page) {
  return page.getByRole('dialog', { name: 'Open this file?' })
}

function toast(page: Page, text: string | RegExp) {
  return page.getByTestId('toast').filter({ hasText: text })
}

async function objectCount(page: Page): Promise<number> {
  return page.evaluate(() => (window as unknown as { __hew_test: TestHarness }).__hew_test.getObjectCount())
}

/** A tab on the app's origin shows the welcome screen on a bare launch (the spec config hides it). */
async function welcomeOnAppOrigin(context: BrowserContext, appOrigin: string): Promise<void> {
  await context.addInitScript((origin: string) => {
    if (location.origin === origin) localStorage.setItem('hew.settings.showWelcome', 'true')
  }, appOrigin)
}

test.describe('site handoff, desktop', () => {
  test('17: the sender button opens a Hew tab with no welcome screen that asks to open the file', async ({
    context,
    baseURL,
  }) => {
    const appUrl = baseURL!
    await welcomeOnAppOrigin(context, new URL(appUrl).origin)
    const sender = await startSender(appUrl)
    const senderPage = await context.newPage()
    await senderPage.goto(sender.url)
    const popup = await openFromSender(context, senderPage, SKP)

    const dialog = confirmation(popup)
    await expect(dialog).toBeVisible({ timeout: 15_000 })
    const host = new URL(sender.origin).host
    await expect(dialog).toContainText(host)
    await expect(dialog).toContainText(SKP)
    await expect(dialog).toContainText(/\(\s*[\d.,]+\s*(B|KB|MB)\s*\)/)
    await expect(popup.getByRole('dialog', { name: /welcome to hew/i })).toHaveCount(0)
    await expect.poll(() => handoffOutcome(senderPage)).toEqual(['received'])
  })

  test('18: Enter opens the .skp; the sender logs received then opened', async ({ context, baseURL }) => {
    const sender = await startSender(baseURL!)
    const senderPage = await context.newPage()
    await senderPage.goto(sender.url)
    const popup = await openFromSender(context, senderPage, SKP)

    await expect(confirmation(popup)).toBeVisible({ timeout: 15_000 })
    await popup.keyboard.press('Enter')

    await expect(confirmation(popup)).toHaveCount(0)
    // An open shows its report as "Open report" (the import report is "Import report" for imports only).
    await expect(popup.getByRole('dialog', { name: /open report/i })).toBeVisible({ timeout: 30_000 })
    await expect.poll(() => handoffOutcome(senderPage)).toEqual(['received', 'result:opened'])
    await expect.poll(() => objectCount(popup), { timeout: 15_000 }).toBeGreaterThan(0)
  })

  test('20: Cancel declines; the sender logs declined and the editor stays empty', async ({ context, baseURL }) => {
    const sender = await startSender(baseURL!)
    const senderPage = await context.newPage()
    await senderPage.goto(sender.url)
    const popup = await openFromSender(context, senderPage, SKP)

    await expect(confirmation(popup)).toBeVisible({ timeout: 15_000 })
    await confirmation(popup).getByRole('button', { name: 'Cancel' }).click()

    await expect.poll(() => handoffOutcome(senderPage)).toEqual(['received', 'result:declined'])
    await expect(confirmation(popup)).toHaveCount(0)
    expect(await objectCount(popup)).toBe(0)
    await expectNoWelcomeOrRecovery(popup)
  })

  test('21: a .hew opens after the same question', async ({ context, baseURL }) => {
    const sender = await startSender(baseURL!)
    const senderPage = await context.newPage()
    await senderPage.goto(sender.url)
    const popup = await openFromSender(context, senderPage, HEW)

    await expect(confirmation(popup)).toBeVisible({ timeout: 15_000 })
    await expect(confirmation(popup)).toContainText(HEW)
    await popup.keyboard.press('Enter')

    await expect.poll(() => handoffOutcome(senderPage)).toEqual(['received', 'result:opened'])
    await expect.poll(() => objectCount(popup), { timeout: 15_000 }).toBeGreaterThan(0)
  })

  test('22: a file that is not .hew or .skp gets the unsupported toast and no dialog', async ({ context, baseURL }) => {
    const sender = await startSender(baseURL!)
    const senderPage = await context.newPage()
    await senderPage.goto(sender.url)
    const popup = await openFromSender(context, senderPage, STL)

    await expect(toast(popup, 'Hew cannot open this kind of file.')).toBeVisible({ timeout: 15_000 })
    await expect(confirmation(popup)).toHaveCount(0)
    await expect.poll(() => handoffOutcome(senderPage)).toEqual(['received', 'result:unsupported'])
    await expectNoWelcomeOrRecovery(popup)
  })

  test('23: a .skp cut to its first half gets an Open failed toast; the sender logs failed', async ({
    context,
    baseURL,
  }) => {
    const sender = await startSender(baseURL!)
    const senderPage = await context.newPage()
    await senderPage.goto(sender.url)
    const popup = await openFromSender(context, senderPage, HALF_SKP)

    await expect(confirmation(popup)).toBeVisible({ timeout: 15_000 })
    await popup.keyboard.press('Enter')

    // The expected ledger row is `skp` (corpus/refusals/LEDGER.tsv); the toast text carries the reason.
    await expect(toast(popup, /Open failed/)).toBeVisible({ timeout: 30_000 })
    await expect.poll(() => handoffOutcome(senderPage)).toEqual(['received', 'result:failed'])
    await expect(confirmation(popup)).toHaveCount(0)
  })

  test('24: a sender origin outside the accepted set is ignored: the tab boots normally and the sender logs no reply', async ({
    context,
    baseURL,
  }) => {
    // Test builds accept 127.0.0.1 and localhost only, so an IPv6 loopback sender is outside the set.
    const sender = await startSender(baseURL!, '::1')
    const senderPage = await context.newPage()
    await senderPage.goto(sender.url)
    const popup = await openFromSender(context, senderPage, SKP)

    // Give the sent file time to arrive and be refused: a refusal has no reply to wait for.
    await popup.waitForTimeout(2_000)
    await expect(confirmation(popup)).toHaveCount(0)
    expect(await objectCount(popup)).toBe(0)
    // The test build posts `ready` to any opener with '*' (D31), so the sender does see `ready`.
    // It never sees `received` or `result`.
    const outcome = await handoffOutcome(senderPage)
    expect(outcome).toEqual([])
  })

  test('25: typing /?handoff=1 boots the welcome screen and drops the parameter', async ({ page, baseURL }) => {
    await page.goto(baseURL!)
    await page.evaluate(() => localStorage.setItem('hew.settings.showWelcome', 'true'))
    await page.goto(`${baseURL}/?handoff=1`)

    await expect(page.getByRole('dialog', { name: /welcome to hew/i })).toBeVisible({ timeout: 20_000 })
    await expect(confirmation(page)).toHaveCount(0)
    await expect.poll(() => new URL(page.url()).searchParams.has('handoff')).toBe(false)
  })

  test('26: reloading a handoff tab after an open boots normally', async ({ context, baseURL }) => {
    const sender = await startSender(baseURL!)
    const senderPage = await context.newPage()
    await senderPage.goto(sender.url)
    const popup = await openFromSender(context, senderPage, SKP)

    await expect(confirmation(popup)).toBeVisible({ timeout: 15_000 })
    await popup.keyboard.press('Enter')
    await expect.poll(() => handoffOutcome(senderPage)).toEqual(['received', 'result:opened'])

    await popup.reload()
    await popup.waitForFunction(() => (window as unknown as { __hew_test?: TestHarness }).__hew_test?.isReady() === true, null, {
      timeout: 20_000,
    })
    await expect(confirmation(popup)).toHaveCount(0)
    await expect.poll(() => new URL(popup.url()).searchParams.has('handoff')).toBe(false)
    // No new handoff: the reload has no parameter, so the sender's log does not grow.
    expect((await handoffOutcome(senderPage))).toEqual(['received', 'result:opened'])
  })
})

test.describe('site handoff, phone with a coarse pointer (Shop Mode)', () => {
  test.use({
    viewport: { width: 390, height: 844 },
    hasTouch: true,
    isMobile: true,
  })

  test('28: Shop Mode asks "Open shared model?" and Open shows the model', async ({ context, baseURL }) => {
    const sender = await startSender(baseURL!)
    const senderPage = await context.newPage()
    await senderPage.goto(sender.url)
    const popup = await openFromSender(context, senderPage, SKP, true)

    const sheet = popup.getByRole('dialog', { name: 'Open shared model?' })
    await expect(sheet).toBeVisible({ timeout: 15_000 })
    await expect(sheet).toContainText(`${new URL(sender.origin).host} wants to open ${SKP}.`)
    await sheet.getByRole('button', { name: 'Open', exact: true }).click()

    await expect(sheet).toHaveCount(0)
    await expect.poll(() => handoffOutcome(senderPage)).toEqual(['received', 'result:opened'])
    await expect(popup.locator('canvas').first()).toBeVisible({ timeout: 20_000 })
  })
})
