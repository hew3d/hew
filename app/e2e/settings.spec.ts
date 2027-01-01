/**
 * The settings overhaul's acceptance lines for the web build (design
 * docs/design/settings-overhaul.md section 8, lines 1 to 3, 5 to 7, 10 to 12,
 * 14 to 23, 26 to 33). Each test is named for its line. The script is the
 * authority: a line that fails because the app does not do what it says is
 * left failing, not bent here.
 *
 * Lines 7 and 28 name the preview build; the production half of line 7 is
 * checked in the production-shape run only. Line 6 is a Mac browser's Cmd+,
 * and skips elsewhere.
 */
import { readdirSync, readFileSync, statSync } from 'node:fs'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { test, expect, type Locator, type Page } from '@playwright/test'
import { isProductionShape, previewFeatures, WALL_SKIP } from './helpers/preview'
import { aim, clickAt, type Ctx } from './helpers/shapes'
import { openPlugins } from './helpers/pluginRealm'
import { storedZipOf as storedZip } from '../src/plugins/storedZip'
import type { CameraParams } from './helpers/projectWorldToScreen'

declare global {
  interface Window {
    __hew_test?: import('../src/test/harness').HewTestHarness
  }
}

type Vec3 = [number, number, number]
const HOME = { position: [8, 6, 8] as Vec3, target: [1, 1, 1] as Vec3, up: [0, 0, 1] as Vec3, fovDeg: 45 }
const AWAY = { position: [-6, -9, 4] as Vec3, target: [0, 0, 0] as Vec3, up: [0, 0, 1] as Vec3, fovDeg: 45 }
const HERE = dirname(fileURLToPath(import.meta.url))
const SAMPLE = resolve(HERE, '../public/samples/cafe-table.hew')
/** The camera the Tape Measure check clicks through (as axes-tool.spec.ts pins it). */
const TAPE_CAMERA: CameraParams = {
  position: { x: 8, y: 6, z: 8 },
  target: { x: 1, y: 1, z: 0 },
  up: { x: 0, y: 0, z: 1 },
  fovDeg: 45,
  near: 0.1,
  far: 1000,
}

/** The nine shortcut categories, in order (design 4.2). */
const CATEGORIES = ['draw', 'modify', 'inspect', 'camera', 'file', 'edit', 'view', 'window', 'help']

/** The entries each page draws on the web (design 4.1), in list order. Preview-only entries are
 *  added where the preview build is under test. */
const WEB_ITEMS: Record<string, string[]> = {
  general: ['language', 'show-welcome'],
  units: ['units-preview', 'units-system', 'units-format', 'units-decimal-mark', 'units-precision'],
  view: ['view-zoom-speed', 'view-smooth-camera', 'view-animate-views', 'view-right-button-pan', 'view-trackpad-navigation', 'view-tool-hints', 'view-tool-pointer', 'view-measurements-position'],
  editing: ['editing-copies-linked', 'editing-linked-notices'],
  appearance: ['theme'],
  library: ['library-folder', 'library-check-updates', 'library-check-sources', 'library-sources'],
  server: ['server'],
  advanced: ['debug-mode', 'diagnostic-log'],
  about: ['about'],
}

const settingsDialog = (page: Page): Locator => page.getByRole('dialog', { name: 'Settings' })

/** `plugins/examples/manifest-only/` as a `.hewplugin`. */
function examplePackage(): Buffer {
  const root = resolve(HERE, '../../plugins/examples/manifest-only')
  const entries: Record<string, Uint8Array> = {}
  for (const name of readdirSync(root, { recursive: true, encoding: 'utf8' })) {
    const path = resolve(root, name)
    if (statSync(path).isFile()) entries[name.split('\\').join('/')] = readFileSync(path)
  }
  return Buffer.from(storedZip(entries))
}

/** Boots the app and waits for the harness, as the other browser specs do. */
async function boot(page: Page): Promise<void> {
  await page.goto('/')
  await page.waitForFunction(() => window.__hew_test?.isReady() === true, null, { timeout: 90_000 })
}

/** Opens Settings with the shortcut, the way a person does (Mod+, is Cmd+, on a Mac and Ctrl+, elsewhere). */
async function openWithShortcut(page: Page): Promise<void> {
  await page.keyboard.press('ControlOrMeta+,')
  await expect(settingsDialog(page)).toBeVisible()
}

/** Closes Settings with its back button, which closes from any level. */
async function closeSettings(page: Page): Promise<void> {
  await settingsDialog(page).locator('[data-settings-back]').click()
  await expect(settingsDialog(page)).toBeHidden()
}

/** Opens a dropdown (role combobox, id settings-<entry>) and picks an option by its value. */
async function pickValue(page: Page, entry: string, value: string): Promise<void> {
  await page.locator(`#settings-${entry}`).click()
  await page.locator(`[role="listbox"] [role="option"][data-value="${value}"]`).click()
}

/** Opens a dropdown and picks the first option that is not the current value. */
async function pickOther(page: Page, entry: string): Promise<string> {
  const control = page.locator(`#settings-${entry}`)
  const current = await control.getAttribute('data-value')
  await control.click()
  const options = page.locator('[role="listbox"] [role="option"]')
  const values = await options.evaluateAll((els) => els.map((e) => e.getAttribute('data-value') ?? ''))
  const next = values.find((v) => v !== current)
  if (next === undefined) throw new Error(`no other option for ${entry}`)
  await page.locator(`[role="listbox"] [role="option"][data-value="${next}"]`).click()
  return next
}

/** Opens a shortcut row: its category, then the row's disclosure. */
async function openRow(page: Page, category: string, command: string): Promise<Locator> {
  await page.locator('#settings-nav-shortcuts').click()
  await page.locator(`[data-settings-category="${category}"]`).click()
  const row = page.locator(`[data-settings-command="${command}"]`)
  const toggle = row.locator('button[aria-expanded]')
  if ((await toggle.getAttribute('aria-expanded')) !== 'true') await toggle.click()
  return row
}

/** Current active tool, by its rail radio (the names are the tool names). */
const activeTool = (page: Page, name: string): Locator => page.getByRole('radio', { name, exact: true })

// ---------------------------------------------------------------- entry points

test.describe('Settings on the web: entry points', () => {
  test('line 1: Ctrl+, opens the page on General and it takes over the window', async ({ page }) => {
    await boot(page)
    await openWithShortcut(page)
    await expect(page.locator('#settings-nav-general')).toHaveAttribute('aria-current', 'page')
    await expect(page.locator('[data-settings-page]')).toBeVisible()
    const box = await page.locator('[data-settings-page]').boundingBox()
    const view = page.viewportSize()!
    expect(box?.width ?? 0).toBeGreaterThanOrEqual(view.width - 1)
    expect(box?.height ?? 0).toBeGreaterThanOrEqual(view.height - 1)
  })

  test('line 2: the gear in the menu bar opens the same page on General', async ({ page }) => {
    await boot(page)
    await page.getByRole('button', { name: 'Settings', exact: true }).first().click()
    await expect(settingsDialog(page)).toBeVisible()
    await expect(page.locator('#settings-nav-general')).toHaveAttribute('aria-current', 'page')
  })

  test('line 3: the command palette runs "Settings…" and the same page opens on General', async ({ page }) => {
    await boot(page)
    await page.keyboard.press('ControlOrMeta+/')
    const palette = page.getByPlaceholder('Search tools, actions, help…')
    await expect(palette).toBeVisible()
    await palette.fill('Settings')
    await page.getByRole('option', { name: /^Settings/ }).first().click()
    await expect(settingsDialog(page)).toBeVisible()
    await expect(page.locator('#settings-nav-general')).toHaveAttribute('aria-current', 'page')
  })

  test('line 5: the app URL with #settings loads the normal app, not Settings', async ({ page }) => {
    await page.goto('/#settings')
    await page.waitForFunction(() => window.__hew_test?.isReady() === true, null, { timeout: 90_000 })
    await expect(page.getByTestId('menu-bar')).toBeVisible()
    await expect(settingsDialog(page)).toHaveCount(0)
  })

  test('line 6: Cmd+, in a browser on a Mac opens the new layout, not the tabs', async ({ page }) => {
    test.skip(process.platform !== 'darwin', `${WALL_SKIP}line 6 is a Mac browser's Cmd+,`)
    await boot(page)
    await page.keyboard.press('Meta+,')
    await expect(settingsDialog(page)).toBeVisible()
    await expect(page.locator('[data-settings-page]')).toBeVisible()
    await expect(page.locator('[id^="settings-nav-"]').first()).toBeVisible()
  })

  test('line 7: the preview build shows ten pages and About, each with its web entries and nothing else', async ({ page }) => {
    test.skip(isProductionShape, `${WALL_SKIP}line 7 names the preview build; the production half is in the next test`)
    await boot(page)
    await openWithShortcut(page)
    const ids = await page.locator('[id^="settings-nav-"]').evaluateAll((els) => els.map((e) => e.id.replace('settings-nav-', '')))
    expect(ids).toEqual(['general', 'units', 'view', 'editing', 'shortcuts', 'appearance', 'library', 'plugins', 'server', 'advanced', 'about'])
    for (const [name, items] of Object.entries({ ...WEB_ITEMS, advanced: [...WEB_ITEMS.advanced, 'preview-features'], plugins: ['plugins'] })) {
      await page.locator(`#settings-nav-${name}`).click()
      const drawn = await page.locator('[data-settings-item]').evaluateAll((els) => els.map((e) => e.getAttribute('data-settings-item')))
      expect(drawn, name).toEqual(items)
    }
    await page.locator('#settings-nav-shortcuts').click()
    const categories = await page.locator('[data-settings-category]').evaluateAll((els) => els.map((e) => e.getAttribute('data-settings-category')))
    expect(categories).toEqual(CATEGORIES)
  })

  test('line 7 (production): the production build shows ten pages and About, with no Preview features section', async ({ page }) => {
    test.skip(!isProductionShape, `${WALL_SKIP}the production half of line 7 runs in the production-shape build`)
    await boot(page)
    await openWithShortcut(page)
    const ids = await page.locator('[id^="settings-nav-"]').evaluateAll((els) => els.map((e) => e.id.replace('settings-nav-', '')))
    expect(ids).toEqual(['general', 'units', 'view', 'editing', 'shortcuts', 'appearance', 'library', 'plugins', 'server', 'advanced', 'about'])
    await page.locator('#settings-nav-advanced').click()
    await expect(settingsDialog(page).getByRole('heading', { name: 'Preview features' })).toHaveCount(0)
  })
})

// ---------------------------------------------------------------- layout

test.describe('Settings on the web: layout', () => {
  test('a narrowed window never leaves the focus on nothing, and typing in the search box goes on', async ({ page }) => {
    await page.setViewportSize({ width: 1200, height: 800 })
    await boot(page)
    await openWithShortcut(page)
    const settings = page.locator('[data-settings-page]')
    const box = page.locator('#settings-search')
    // A navigation item, which the narrowest width hides.
    await page.locator('#settings-nav-general').focus()
    await page.setViewportSize({ width: 500, height: 800 })
    await expect(page.locator('.hws-scroll')).toBeFocused()
    // The empty search box, moved above the content.
    for (const width of [800, 500]) {
      await page.setViewportSize({ width: 1200, height: 800 })
      await expect(settings).toHaveAttribute('data-settings-nav', 'full')
      await box.focus()
      await page.setViewportSize({ width, height: 800 })
      await expect(settings).not.toHaveAttribute('data-settings-nav', 'full')
      await expect(box).toBeFocused()
    }
    // Typing goes on across every step.
    await page.keyboard.type('th')
    for (const [width, rest] of [[800, 'e'], [1200, 'm'], [500, 'e']] as const) {
      await page.setViewportSize({ width, height: 800 })
      await expect(box).toBeFocused()
      await page.keyboard.type(rest)
    }
    await expect(box).toHaveValue('theme')
  })

  test('line 10: the navigation is a full pane, an icon strip, then a hamburger as the window narrows; nothing clips at 400 px', async ({ page }) => {
    await boot(page)
    await openWithShortcut(page)
    const root = settingsDialog(page)
    await page.setViewportSize({ width: 1100, height: 800 })
    await expect(page.locator('[data-settings-page]')).toHaveAttribute('data-settings-nav', 'full')
    await page.setViewportSize({ width: 800, height: 800 })
    await expect(page.locator('[data-settings-page]')).toHaveAttribute('data-settings-nav', 'icons')
    await page.setViewportSize({ width: 600, height: 800 })
    await expect(page.locator('[data-settings-page]')).toHaveAttribute('data-settings-nav', 'overlay')
    await expect(root.locator('[data-settings-menu]')).toBeVisible()
    await page.setViewportSize({ width: 400, height: 800 })
    await root.locator('[data-settings-menu]').click()
    await page.locator('#settings-nav-units').click()
    const view = page.viewportSize()!
    const overflow = await page.locator('[data-settings-item]').evaluateAll((els) =>
      els
        .filter((e) => (e as HTMLElement).offsetParent !== null)
        .map((e) => {
          const r = e.getBoundingClientRect()
          return { id: e.getAttribute('data-settings-item'), left: r.left, right: r.right }
        }),
    )
    for (const o of overflow) {
      expect(o.left, `${o.id} left`).toBeGreaterThanOrEqual(-1)
      expect(o.right, `${o.id} right`).toBeLessThanOrEqual(view.width + 1)
    }
  })

  test('line 11: App theme Dark, then Light: the page follows at once, and so does the app after Settings closes', async ({ page }) => {
    await boot(page)
    await openWithShortcut(page)
    await page.locator('#settings-nav-appearance').click()
    await page.locator('#settings-theme').click()
    await page.getByRole('option', { name: 'Dark', exact: true }).click()
    await expect(page.locator('html')).toHaveAttribute('data-theme', 'dark')
    await page.locator('#settings-theme').click()
    await page.getByRole('option', { name: 'Light', exact: true }).click()
    await expect(page.locator('html')).toHaveAttribute('data-theme', 'light')
    await closeSettings(page)
    await expect(page.locator('html')).toHaveAttribute('data-theme', 'light')
  })

  test('line 12: Language Arabic mirrors the layout; setting it back restores it', async ({ page }) => {
    await boot(page)
    await openWithShortcut(page)
    await page.locator('#settings-nav-general').click()
    const original = (await page.locator('#settings-language').getAttribute('data-value')) ?? 'system'
    await pickValue(page, 'language', 'ar')
    await expect(page.locator('html')).toHaveAttribute('dir', 'rtl')
    await expect(page.locator('html')).toHaveAttribute('lang', 'ar')
    await pickValue(page, 'language', original)
    await expect(page.locator('html')).not.toHaveAttribute('dir', 'rtl')
  })
})

// ---------------------------------------------------------------- settings behavior

test.describe('Settings on the web: behavior', () => {
  test('line 14: changing format and precision moves the preview, and a Tape Measure readout follows after Settings closes', async ({ page }) => {
    const ctx: Ctx = await aim(page, TAPE_CAMERA)
    await page.evaluate(() => window.__hew_test!.drawBox([0, 0, 0], [2, 2, 0], 2))
    await page.getByRole('radio', { name: 'Tape Measure', exact: true }).click()
    await clickAt(page, ctx, 0, 0, 0)
    await clickAt(page, ctx, 2, 0, 0)
    const readout = page.getByTestId('measurement-box')
    await expect(readout).toBeVisible()
    const readoutBefore = await readout.textContent()
    await openWithShortcut(page)
    await page.locator('#settings-nav-units').click()
    const samples = page.locator('[data-settings-sample]')
    const before = await samples.allTextContents()
    expect(before).toHaveLength(3)
    await pickOther(page, 'units-format')
    await pickOther(page, 'units-precision')
    await expect.poll(() => samples.allTextContents()).not.toEqual(before)
    await closeSettings(page)
    await expect.poll(() => readout.textContent(), { timeout: 5_000 }).not.toEqual(readoutBefore)
  })

  test('line 15: Coast after a drag on shows a reset button; reset turns the switch back off and the button goes away', async ({ page }) => {
    await boot(page)
    await openWithShortcut(page)
    await page.locator('#settings-nav-view').click()
    const smooth = page.locator('#settings-view-smooth-camera')
    await expect(smooth).toHaveAttribute('aria-checked', 'false')
    const reset = page.locator('[data-settings-reset="view-smooth-camera"]')
    await expect(reset).toHaveCount(0)
    await smooth.click()
    await expect(smooth).toHaveAttribute('aria-checked', 'true')
    await expect(reset).toBeVisible()
    await reset.click()
    await expect(smooth).toHaveAttribute('aria-checked', 'false')
    await expect(reset).toHaveCount(0)
  })

  test('line 16: Measurement system and Length format show no reset button', async ({ page }) => {
    await boot(page)
    await openWithShortcut(page)
    await page.locator('#settings-nav-units').click()
    await pickOther(page, 'units-system')
    await pickOther(page, 'units-format')
    await expect(page.locator('[data-settings-reset="units-system"]')).toHaveCount(0)
    await expect(page.locator('[data-settings-reset="units-format"]')).toHaveCount(0)
  })

  test('line 17: search "precision", choose it: Units opens with the Precision card flashed and its control focused', async ({ page }) => {
    await boot(page)
    await openWithShortcut(page)
    await page.locator('#settings-search').fill('precision')
    await page.locator('[data-settings-result="units-precision"]').click()
    await expect(page.locator('#settings-nav-units')).toHaveAttribute('aria-current', 'page')
    await expect(page.locator('[data-settings-item="units-precision"]')).toHaveAttribute('data-settings-flash')
    await expect(page.locator('#settings-units-precision')).toBeFocused()
  })

  test('line 18: search "orbit", choose it: the Camera shortcuts open at Orbit', async ({ page }) => {
    await boot(page)
    await openWithShortcut(page)
    await page.locator('#settings-search').fill('orbit')
    await page.locator('[data-settings-result-command="tool-orbit"]').click()
    await expect(page.locator('#settings-nav-shortcuts')).toHaveAttribute('aria-current', 'page')
    await expect(page.locator('[data-settings-breadcrumb]')).toContainText('Camera')
    const row = page.locator('[data-settings-command="tool-orbit"]')
    await expect(row).toBeVisible()
    await expect(row.locator('button[aria-expanded]')).toHaveAttribute('aria-expanded', 'true')
  })

  test('line 19: on web, search "upload" finds nothing', async ({ page }) => {
    await boot(page)
    await openWithShortcut(page)
    await page.locator('#settings-search').fill('upload')
    await expect(page.locator('[data-settings-results]')).toBeVisible()
    await expect(page.locator('[data-settings-result], [data-settings-result-command]')).toHaveCount(0)
    await expect(page.locator('[data-settings-results]')).toContainText('No matches')
  })

  test('line 20: Draw > Line: add a shortcut; it shows on the row and Draw shows "1 changed"; the shortcut starts Line after Settings closes', async ({ page }) => {
    await boot(page)
    await openWithShortcut(page)
    const row = await openRow(page, 'draw', 'tool-line')
    const before = await row.locator('[data-settings-remove]').count()
    await row.locator('[data-settings-add]').click()
    await page.keyboard.press('Alt+Shift+L')
    await expect(row.locator('[data-settings-remove]')).toHaveCount(before + 1)
    // The card is on the top level, not the sub-page, where the count is read.
    await page.locator('#settings-nav-shortcuts').click()
    await expect(page.locator('[data-settings-category="draw"]')).toHaveAttribute('data-settings-changed', '1')
    await expect(page.locator('[data-settings-category="draw"]')).toContainText('1 changed')
    await closeSettings(page)
    await page.keyboard.press('Alt+Shift+L')
    await expect(activeTool(page, 'Line')).toBeChecked()
  })

  test('line 21: recording a shortcut another command owns warns and names it; Reassign moves it', async ({ page }) => {
    await boot(page)
    await openWithShortcut(page)
    const row = await openRow(page, 'draw', 'tool-rectangle')
    const before = await row.locator('[data-settings-remove]').count()
    await row.locator('[data-settings-add]').click()
    await page.keyboard.press('L')
    const alert = row.getByRole('alert')
    await expect(alert).toContainText('Line')
    await alert.getByRole('button', { name: 'Reassign', exact: true }).click()
    await expect(row.locator('[data-settings-remove]')).toHaveCount(before + 1)
    expect(await page.evaluate(() => window.__hew_test!.commandForChord('L'))).toBe('tool-rectangle')
  })

  test('line 22: while recording, Ctrl+F is recorded and not run; a new recording stopped with Esc leaves Settings open', async ({ page }) => {
    await boot(page)
    await openWithShortcut(page)
    const row = await openRow(page, 'draw', 'tool-line')
    const before = await row.locator('[data-settings-remove]').count()
    await row.locator('[data-settings-add]').click()
    await page.keyboard.press('Control+f')
    await expect(row.locator('[data-settings-remove]')).toHaveCount(before + 1)
    // The stored chord is read back from the row, so the check does not depend on how a platform spells it.
    const stored = await row.locator('[data-settings-remove]').last().getAttribute('data-settings-remove')
    expect(await page.evaluate((c) => window.__hew_test!.commandForChord(c!), stored)).toBe('tool-line')
    await expect(page.locator('#settings-search')).not.toBeFocused()
    await row.locator('[data-settings-add]').click()
    await page.keyboard.press('Escape')
    await expect(settingsDialog(page)).toBeVisible()
    await expect(row.locator('[data-settings-remove="Escape"]')).toHaveCount(0)
  })

  test('line 23: Reset all shortcuts and confirm: the counts clear and the button is disabled', async ({ page }) => {
    await boot(page)
    await openWithShortcut(page)
    const row = await openRow(page, 'draw', 'tool-line')
    await row.locator('[data-settings-add]').click()
    await page.keyboard.press('Alt+Shift+L')
    await page.locator('#settings-nav-shortcuts').click()
    await expect(page.locator('[data-settings-category="draw"]')).toHaveAttribute('data-settings-changed', '1')
    const resetAll = page.locator('[data-settings-reset-all]')
    await expect(resetAll).toBeEnabled()
    // Let the page's entrance animation end. A click during it makes Playwright scroll the page to
    // retry, and the late scroll event closes the flyout just opened.
    await page.locator('.hws-scroll > *').first().evaluate((el) => Promise.all(el.getAnimations().map((a) => a.finished)))
    await resetAll.click()
    await page.locator('[data-settings-reset-all-confirm]').click()
    await expect(page.locator('[data-settings-changed]')).toHaveCount(0)
    await expect(page.locator('[data-settings-reset-all]')).toBeDisabled()
  })

  test('line 26: the welcome-screen switch off stops it at reload; on again shows it with its own checkbox on', async ({ page }) => {
    await page.goto('/')
    await page.waitForFunction(() => window.__hew_test?.isReady() === true, null, { timeout: 90_000 })
    await page.evaluate(() => localStorage.setItem('hew.settings.showWelcome', 'true'))
    await page.reload()
    await page.waitForFunction(() => window.__hew_test?.isReady() === true, null, { timeout: 90_000 })
    const welcome = page.getByRole('dialog', { name: 'Welcome to Hew' })
    await expect(welcome).toBeVisible()
    await page.keyboard.press('Escape')
    await expect(welcome).toBeHidden()
    await openWithShortcut(page)
    await page.locator('#settings-nav-general').click()
    await page.locator('#settings-show-welcome').click()
    await expect(page.locator('#settings-show-welcome')).toHaveAttribute('aria-checked', 'false')
    await closeSettings(page)
    await page.reload()
    await page.waitForFunction(() => window.__hew_test?.isReady() === true, null, { timeout: 90_000 })
    await expect(welcome).toHaveCount(0)
    await openWithShortcut(page)
    await page.locator('#settings-nav-general').click()
    await page.locator('#settings-show-welcome').click()
    await expect(page.locator('#settings-show-welcome')).toHaveAttribute('aria-checked', 'true')
    await closeSettings(page)
    await page.reload()
    await page.waitForFunction(() => window.__hew_test?.isReady() === true, null, { timeout: 90_000 })
    await expect(welcome).toBeVisible()
    await expect(welcome.getByRole('checkbox').first()).toBeChecked()
  })

  test('line 27: About shows the terracotta icon, the version and five buttons; Hew Help keeps Settings open; Report Bug closes it', async ({ page, context }) => {
    await boot(page)
    await openWithShortcut(page)
    await page.locator('#settings-nav-about').click()
    const about = settingsDialog(page)
    await expect(about.locator('img[src*="terracotta"]')).toBeVisible()
    await expect(about).toContainText(/\d+\.\d+/)
    await expect(about.locator('[data-settings-about]')).toHaveCount(5)
    const popup = context.waitForEvent('page', { timeout: 10_000 }).catch(() => null)
    await about.locator('[data-settings-about="help"]').click()
    expect(await popup).not.toBeNull()
    await expect(settingsDialog(page)).toBeVisible()
    await about.locator('[data-settings-about="report-bug"]').click()
    await expect(settingsDialog(page)).toBeHidden()
    await expect(page.getByRole('dialog', { name: /report/i })).toBeVisible()
  })

  test('line 28: in the preview build a preview feature switched off says it takes effect at the next start', async ({ page }) => {
    test.skip(isProductionShape, `${WALL_SKIP}line 28 is a preview-build line`)
    const feature = previewFeatures().find((f) => f.defaultOn !== false)
    test.skip(feature === undefined, `${WALL_SKIP}no default-on preview feature in the registry`)
    await boot(page)
    await openWithShortcut(page)
    await page.locator('#settings-nav-advanced').click()
    const row = page.locator('[data-settings-item="preview-features"]')
    await row.locator(`[data-preview-switch="${feature!.id}"]`).click()
    await expect(row).toContainText(/next time Hew starts/)
  })
})

// ---------------------------------------------------------------- the keyboard

test.describe('Settings on the web: keyboard', () => {
  test('41: open Settings, press Down twice and Enter, and the third page shows', async ({ page }) => {
    await boot(page)
    await openWithShortcut(page)
    await expect(page.locator('#settings-nav-general')).toBeFocused()
    await page.keyboard.press('ArrowDown')
    await page.keyboard.press('ArrowDown')
    await page.keyboard.press('Enter')
    await expect(page.locator('#settings-nav-view')).toHaveAttribute('aria-current', 'page')
    await expect(page.locator('[data-settings-item="view-zoom-speed"]')).toBeVisible()
  })

  test('42: Tab from the navigation reaches a switch and Space toggles it', async ({ page }) => {
    await boot(page)
    await openWithShortcut(page)
    await page.locator('#settings-nav-general').focus()
    const welcome = page.locator('#settings-show-welcome')
    // General has one dropdown, then the welcome card's Reset button (the
    // seeded showWelcome is off its default), then the switch.
    await page.keyboard.press('Tab')
    await expect(page.locator('#settings-language')).toBeFocused()
    await page.keyboard.press('Tab')
    await expect(page.locator('[data-settings-reset="show-welcome"]')).toBeFocused()
    await page.keyboard.press('Tab')
    await expect(welcome).toBeFocused()
    const before = await welcome.getAttribute('aria-checked')
    await page.keyboard.press('Space')
    await expect(welcome).toHaveAttribute('aria-checked', before === 'true' ? 'false' : 'true')
  })
})

// ---------------------------------------------------------------- the open state

test.describe('Settings on the web: the open state', () => {
  test('line 29: with Settings open, L, Ctrl+Z, Ctrl+V and a Ctrl tap do nothing to the document or the tool', async ({ page }) => {
    await boot(page)
    await page.evaluate(() => window.__hew_test!.drawBox([0, 0, 0], [2, 2, 0], 2))
    const before = await page.evaluate(() => window.__hew_test!.getObjectCount())
    await openWithShortcut(page)
    await page.keyboard.press('l')
    await page.keyboard.press('ControlOrMeta+z')
    await page.keyboard.press('ControlOrMeta+v')
    await page.keyboard.press('Control')
    await closeSettings(page)
    expect(await page.evaluate(() => window.__hew_test!.getObjectCount())).toBe(before)
    await expect(activeTool(page, 'Select')).toBeChecked()
  })

  test('line 30: Esc steps up from a shortcuts sub-page; Esc again closes; reopening shows Keyboard shortcuts at its top level', async ({ page }) => {
    await boot(page)
    await openWithShortcut(page)
    await page.locator('#settings-nav-shortcuts').click()
    await page.locator('[data-settings-category="draw"]').click()
    await expect(page.locator('[data-settings-breadcrumb]')).toContainText('Draw')
    await page.keyboard.press('Escape')
    await expect(page.locator('[data-settings-category]').first()).toBeVisible()
    await expect(page.locator('[data-settings-breadcrumb]')).not.toContainText('Draw')
    await page.keyboard.press('Escape')
    await expect(settingsDialog(page)).toBeHidden()
    await openWithShortcut(page)
    await expect(page.locator('#settings-nav-shortcuts')).toHaveAttribute('aria-current', 'page')
    await expect(page.locator('[data-settings-category]').first()).toBeVisible()
  })

  test('line 31: the palette opens from the search box and "Zoom Extents" closes Settings and fills the view', async ({ page }) => {
    await boot(page)
    await page.evaluate(() => window.__hew_test!.drawBox([0, 0, 0], [2, 2, 0], 2))
    await page.evaluate((cam) => window.__hew_test!.setCamera(cam), AWAY)
    await openWithShortcut(page)
    await page.locator('#settings-search').click()
    await page.keyboard.press('ControlOrMeta+/')
    const palette = page.getByPlaceholder('Search tools, actions, help…')
    await expect(palette).toBeVisible()
    await palette.fill('Zoom Extents')
    await page.getByRole('option', { name: /Zoom Extents/ }).first().click()
    await expect(settingsDialog(page)).toBeHidden()
    await expect
      .poll(async () => {
        const t = (await page.evaluate(() => window.__hew_test!.getCameraState())).target
        return Math.hypot(t[0] - 1, t[1] - 1, t[2] - 1)
      }, { timeout: 5_000 })
      .toBeLessThan(0.2)
  })

  test('line 32: the browser Back button closes Settings and the app stays loaded; Forward changes nothing', async ({ page }) => {
    await boot(page)
    await openWithShortcut(page)
    await page.goBack()
    await expect(settingsDialog(page)).toBeHidden()
    await expect(page.getByTestId('menu-bar')).toBeVisible()
    expect(await page.evaluate(() => window.__hew_test!.isReady())).toBe(true)
    await page.goForward()
    await expect(settingsDialog(page)).toBeHidden()
  })

  test('line 33: with unsaved changes, a .hew dropped on the page closes Settings, shows the prompt, and after it the file opens', async ({ page }) => {
    await boot(page)
    await page.evaluate(() => window.__hew_test!.drawBox([0, 0, 0], [2, 2, 0], 2))
    await openWithShortcut(page)
    const bytes = [...readFileSync(SAMPLE)]
    await page.evaluate(async (data) => {
      const file = new File([new Uint8Array(data)], 'cafe-table.hew', { type: 'application/octet-stream' })
      const dt = new DataTransfer()
      dt.items.add(file)
      const target = document.querySelector('[data-settings-page]') as HTMLElement
      target.dispatchEvent(new DragEvent('dragover', { bubbles: true, cancelable: true, dataTransfer: dt }))
      target.dispatchEvent(new DragEvent('drop', { bubbles: true, cancelable: true, dataTransfer: dt }))
    }, bytes)
    await expect(settingsDialog(page)).toBeHidden()
    const prompt = page.getByRole('dialog', { name: 'Unsaved changes' })
    await expect(prompt).toBeVisible()
    await prompt.getByRole('button', { name: /Don.t Save/ }).click()
    await expect(prompt).toBeHidden()
    await expect.poll(() => page.evaluate(() => window.__hew_test!.getObjectCount())).toBeGreaterThan(0)
  })
})

// ---------------------------------------------------------------- the turn-on sheet

test.describe('Settings on the web: the turn-on sheet', () => {
  test('Tab and Shift+Tab go between Cancel and Turn On and never leave the sheet', async ({ page }) => {
    await boot(page)
    // Installed through the Library, turned off there, then turned on here.
    await openPlugins(page)
    await page.locator('input[type=file][aria-label="Plugin package"]').setInputFiles({
      name: 'manifest-only.hewplugin',
      mimeType: 'application/octet-stream',
      buffer: examplePackage(),
    })
    await page.getByRole('dialog', { name: 'Install Manifest Only?' }).getByRole('button', { name: 'Install' }).click()
    const toggle = page.getByRole('switch', { name: 'Turn Manifest Only on or off' })
    await toggle.click()
    await expect(toggle).not.toBeChecked()
    // No reload: the store may not outlast one in this browser.
    await page.keyboard.press('Escape')
    await openWithShortcut(page)
    await page.locator('#settings-nav-plugins').click()
    await page.getByRole('switch', { name: 'Manifest Only' }).click()
    const sheet = page.getByRole('dialog', { name: 'Turn on this plugin?' })
    const cancel = sheet.getByRole('button', { name: 'Cancel' })
    const turnOn = sheet.getByRole('button', { name: 'Turn On' })
    await expect(cancel).toBeFocused()
    for (const key of ['Tab', 'Shift+Tab']) {
      for (const next of [turnOn, cancel, turnOn, cancel]) {
        await page.keyboard.press(key)
        await expect(next).toBeFocused()
      }
    }
  })
})

test.describe('the keyboard stays off the covered window', () => {
  /** Where the focus is: in the page, on nothing, or on something outside the page. */
  const focusAt = (page: Page): Promise<string> =>
    page.evaluate(() => {
      const at = document.activeElement
      if (at === null || at === document.body || at === document.documentElement) return 'nothing'
      if (at.closest('[data-settings-page]') !== null) return 'page'
      return `outside: ${at.outerHTML.slice(0, 160)}`
    })

  test('Tab and Shift+Tab never land on a control the page covers', async ({ page }) => {
    await boot(page)
    await openWithShortcut(page)
    await expect.poll(() => focusAt(page)).toBe('page')
    const seen: string[] = []
    // Backward from the page root, where the covered controls come first.
    for (let i = 0; i < 6; i++) {
      await page.keyboard.press('Shift+Tab')
      seen.push(await focusAt(page))
    }
    // Forward after a clicked card goes away and takes the focus with it.
    await page.locator('#settings-nav-shortcuts').click()
    await page.locator('[data-settings-category="draw"]').click()
    for (let i = 0; i < 6; i++) {
      await page.keyboard.press('Tab')
      seen.push(await focusAt(page))
    }
    expect(seen.filter((at) => at.startsWith('outside'))).toEqual([])
    // And the window takes the keyboard again once Settings is gone.
    await closeSettings(page)
    await expect(page.locator('[data-behind-settings] [inert] canvas')).toHaveCount(0)
    await page.getByTitle('Rectangle (R)').focus()
    expect(await focusAt(page)).toContain('outside')
  })

  test('a toast over the page is still reached with the keyboard', async ({ page }) => {
    await boot(page)
    await openWithShortcut(page)
    await page.evaluate(() => {
      const dt = new DataTransfer()
      dt.items.add(new File([new Uint8Array([1])], 'tool.hewplugin'))
      document.querySelector('[data-settings-page]')!
        .dispatchEvent(new DragEvent('drop', { bubbles: true, cancelable: true, dataTransfer: dt }))
    })
    const button = page.getByRole('button', { name: 'Open Plugins' })
    await expect(button).toBeVisible()
    await button.focus()
    await expect(button).toBeFocused()
    await page.keyboard.press('Enter')
    await expect(settingsDialog(page)).toBeHidden()
  })
})
