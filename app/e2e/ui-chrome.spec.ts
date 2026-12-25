import { test, expect } from '@playwright/test'
import { isMac } from './helpers/platform'

/**
 * UI-chrome behavior spec — the DOM half of the app the semantic-harness
 * specs deliberately bypass (tools.spec.ts drives the kernel directly; this
 * file proves the chrome that *reaches* those kernel ops is wired).
 *
 * Covers the 2026-07 testing-fix surfaces that until now had only Vitest
 * component coverage:
 *   - Tool rail radio activation + bare-letter shortcuts.
 *   - Contextual dock: empty-context verbs incl. Arc, the honest
 *     active-tool highlight (aria-pressed), verb dispatch, and the
 *     selection-driven context swap ( +).
 *   - The unified File ▸ Export… dialog : single menu entry,
 *     format select, Cancel/Escape. The final Export click is NOT driven
 *     here — it enters the platform file-save layer (FSAA/anchor download),
 *     which is host-specific; the dialog's callback contract is unit-tested
 *     in dialogs.test.tsx.
 *   - Command palette: Ctrl+K opens, fuzzy-run activates a tool.
 *
 * Assertions go through ARIA state (role=radio aria-checked, aria-pressed)
 * — the same contract a screen reader gets, so the tests don't couple to
 * styling.
 */

declare global {
  interface Window {
    __hew_test?: import('../src/test/harness').HewTestHarness
  }
}

test.beforeEach(async ({ page }) => {
  await page.goto('/')
  await page.waitForFunction(() => window.__hew_test?.isReady() === true, null, {
    timeout: 15_000,
  })
})

// ---------------------------------------------------------------------------
// Tool rail
// ---------------------------------------------------------------------------

test('tool rail: Select is the default active tool', async ({ page }) => {
  const rail = page.getByRole('radiogroup', { name: 'Tools' })
  await expect(rail.getByRole('radio', { name: 'Select' })).toHaveAttribute('aria-checked', 'true')
})

test('tool rail: clicking a row activates that tool (radio semantics)', async ({ page }) => {
  const rail = page.getByRole('radiogroup', { name: 'Tools' })
  await rail.getByRole('radio', { name: 'Arc' }).click()
  await expect(rail.getByRole('radio', { name: 'Arc' })).toHaveAttribute('aria-checked', 'true')
  // Radio behavior: exactly one active — the previous tool went inactive.
  await expect(rail.getByRole('radio', { name: 'Select' })).toHaveAttribute('aria-checked', 'false')

  await rail.getByRole('radio', { name: 'Push/Pull' }).click()
  await expect(rail.getByRole('radio', { name: 'Push/Pull' })).toHaveAttribute('aria-checked', 'true')
  await expect(rail.getByRole('radio', { name: 'Arc' })).toHaveAttribute('aria-checked', 'false')
})

test('keyboard: bare-letter tool shortcuts switch tools; Space returns to Select', async ({
  page,
}) => {
  const rail = page.getByRole('radiogroup', { name: 'Tools' })
  // The canvas (not an input) must have focus for bare letters to fire.
  await page.locator('canvas').first().click({ position: { x: 10, y: 10 } })

  await page.keyboard.press('r')
  await expect(rail.getByRole('radio', { name: 'Rectangle' })).toHaveAttribute('aria-checked', 'true')

  await page.keyboard.press('a')
  await expect(rail.getByRole('radio', { name: 'Arc' })).toHaveAttribute('aria-checked', 'true')

  await page.keyboard.press('c')
  await expect(rail.getByRole('radio', { name: 'Circle' })).toHaveAttribute('aria-checked', 'true')

  await page.keyboard.press(' ')
  await expect(rail.getByRole('radio', { name: 'Select' })).toHaveAttribute('aria-checked', 'true')
})

// ---------------------------------------------------------------------------
// Contextual dock (es)
// ---------------------------------------------------------------------------

/** The dock container (`.hew-dock`) — scoping avoids matching rail rows with
 * the same accessible names. */
function dock(page: import('@playwright/test').Page) {
  return page.locator('.hew-dock')
}

test('dock: empty context shows the DRAW verb set including Arc', async ({ page }) => {
  await expect(dock(page)).toBeVisible()
  await expect(dock(page)).toContainText('DRAW')
  for (const verb of ['Rectangle', 'Line', 'Circle', 'Arc']) {
    await expect(dock(page).getByRole('button', { name: verb })).toBeVisible()
  }
})

test('dock: only the ACTUAL active tool is highlighted — never the first verb by default', async ({
  page,
}) => {
  // Fresh app: active tool is Select, which has no dock verb → nothing pressed.
  for (const verb of ['Rectangle', 'Line', 'Circle', 'Arc']) {
    await expect(dock(page).getByRole('button', { name: verb })).toHaveAttribute(
      'aria-pressed',
      'false',
    )
  }

  // Activate Arc via its rail row: Arc lights up; Rectangle (the first verb —
  // the old phantom-"primary" bug) stays unpressed.
  await page.getByRole('radiogroup', { name: 'Tools' }).getByRole('radio', { name: 'Arc' }).click()
  await expect(dock(page).getByRole('button', { name: 'Arc' })).toHaveAttribute('aria-pressed', 'true')
  await expect(dock(page).getByRole('button', { name: 'Rectangle' })).toHaveAttribute(
    'aria-pressed',
    'false',
  )
})

test('dock: clicking a verb dispatches the tool action (same path as menus)', async ({ page }, testInfo) => {
  // Where the press and the release land, for a failure's log: a click that
  // activates nothing is otherwise silent. No log left means a page reload.
  await page.evaluate(() => {
    const log: string[] = []
    Object.assign(window, { __pointerLog: log })
    for (const type of ['pointerdown', 'pointerup', 'click']) {
      window.addEventListener(type, (event) => {
        const { target, clientX, clientY } = event as MouseEvent
        const verb = (target as Element).closest('[data-dock-verb]')?.getAttribute('data-dock-verb')
        log.push(`${type} ${verb ?? (target as Element).outerHTML.slice(0, 80)} at ${clientX},${clientY}`)
      }, true)
    }
  })
  await dock(page).getByRole('button', { name: 'Circle' }).click()
  try {
    await expect(
      page.getByRole('radiogroup', { name: 'Tools' }).getByRole('radio', { name: 'Circle' }),
    ).toHaveAttribute('aria-checked', 'true')
  } catch (error) {
    // Collecting the evidence must never replace the failure being reported.
    const unread = (e: unknown) => String(e)
    const evidence = JSON.stringify({
      pointer: await page
        .evaluate(() => (window as { __pointerLog?: string[] }).__pointerLog ?? null)
        .catch(unread),
      button: await dock(page).getByRole('button', { name: 'Circle' }).boundingBox().catch(unread),
    })
    console.log(`dock click evidence: ${evidence}`)
    await testInfo.attach('dock-click.json', { body: evidence, contentType: 'application/json' })
    throw error
  }
  await expect(dock(page).getByRole('button', { name: 'Circle' })).toHaveAttribute(
    'aria-pressed',
    'true',
  )
})

test('dock: selecting an object swaps the context chip and verb set', async ({ page }) => {
  // Build + select an object through the harness (object creation itself is
  // tools.spec.ts territory; the dock's reaction to selection is the subject).
  const boxId = await page.evaluate(() => window.__hew_test!.drawBox([0, 0, 0], [1, 1, 0], 1))
  await page.evaluate((id) => window.__hew_test!.selectObjects([id]), boxId)
  await page.waitForFunction(() => window.__hew_test!.getSelection().length === 1)

  await expect(dock(page)).toContainText('OBJECT')
  for (const verb of ['Push/Pull', 'Move', 'Paint', 'Erase']) {
    await expect(dock(page).getByRole('button', { name: verb })).toBeVisible()
  }
  // The DRAW set is gone.
  await expect(dock(page).getByRole('button', { name: 'Arc' })).toHaveCount(0)

  // Clearing the selection returns the DRAW context.
  await page.evaluate(() => window.__hew_test!.selectObjects([]))
  await expect(dock(page)).toContainText('DRAW')
})

// ---------------------------------------------------------------------------
// Unified Export dialog
// ---------------------------------------------------------------------------

test('export: File ▸ Export… opens ONE dialog with a glTF/STL/3MF/USDZ/SVG/SketchUp format select', async ({ page }) => {
  const menuBar = page.getByTestId('menu-bar')
  await menuBar.getByRole('button', { name: 'File' }).click()

  // Exactly one export entry — the old separate "Export STL…" item is gone.
  await expect(page.getByText('Export STL…')).toHaveCount(0)
  await page.getByText('Export…', { exact: true }).click()

  const dialog = page.getByRole('dialog', { name: 'Export' })
  await expect(dialog).toBeVisible()

  // Every format is offered in the select; glTF is the default.
  const select = dialog.locator('#export-format-select')
  await expect(select).toHaveValue('glb')
  const options = select.locator('option')
  // Six formats; SketchUp is one entry, its versions are in the Version select.
  await expect(options).toHaveCount(6)
  await expect(options.nth(0)).toContainText('glTF')
  await expect(options.nth(1)).toContainText('STL')
  await expect(options.nth(2)).toContainText('3MF')
  await expect(options.nth(3)).toContainText('USDZ')
  await expect(options.nth(4)).toContainText('SVG')
  await expect(options.nth(5)).toContainText('SketchUp (.skp)')

  // Format is switchable.
  await select.selectOption('stl')
  await expect(select).toHaveValue('stl')
  await select.selectOption('3mf')
  await expect(select).toHaveValue('3mf')

  // Cancel closes without exporting.
  await dialog.getByRole('button', { name: 'Cancel' }).click()
  await expect(dialog).not.toBeVisible()
})

test('export: Escape closes the dialog', async ({ page }) => {
  const menuBar = page.getByTestId('menu-bar')
  await menuBar.getByRole('button', { name: 'File' }).click()
  await page.getByText('Export…', { exact: true }).click()

  const dialog = page.getByRole('dialog', { name: 'Export' })
  await expect(dialog).toBeVisible()
  await page.keyboard.press('Escape')
  await expect(dialog).not.toBeVisible()
})

// ---------------------------------------------------------------------------
// Command palette
// ---------------------------------------------------------------------------

test('palette: the resting search field at the top of the tool rail opens it', async ({
  page,
}) => {
  await page.getByRole('button', { name: 'Search tools, actions, help' }).click()
  const palette = page.getByRole('dialog', { name: 'Command palette' })
  await expect(palette).toBeVisible()
  // The palette handles Escape via React onKeyDown INSIDE the dialog, and
  // focuses its input one animation frame after opening — an Escape pressed
  // before that focus lands goes nowhere and the palette stays open (hit
  // deterministically on a cold page). Synchronize on the focus the
  // component itself establishes before sending the key.
  await expect(palette.getByRole('textbox', { name: 'Search' })).toBeFocused()
  await page.keyboard.press('Escape')
  await expect(palette).not.toBeVisible()
})

test('palette: Ctrl+K opens it; running a tool entry activates the tool', async ({ page }) => {
  await page.keyboard.press(isMac ? 'Meta+/' : 'Control+k')
  const palette = page.getByRole('dialog', { name: 'Command palette' })
  await expect(palette).toBeVisible()

  await palette.getByRole('textbox', { name: 'Search' }).fill('arc')
  // The Arc tool entry surfaces; run the top match.
  await expect(palette.getByRole('option', { name: /Arc/ }).first()).toBeVisible()
  await page.keyboard.press('Enter')

  await expect(palette).not.toBeVisible()
  await expect(
    page.getByRole('radiogroup', { name: 'Tools' }).getByRole('radio', { name: 'Arc' }),
  ).toHaveAttribute('aria-checked', 'true')
})

test('palette: a pointer parked over the list never steals the keyboard selection', async ({
  page,
}) => {
  const palette = page.getByRole('dialog', { name: 'Command palette' })
  const search = palette.getByRole('textbox', { name: 'Search' })
  const selected = palette.locator('[role=option][aria-selected=true]')

  // First use: mouse. The pointer is left resting over the list.
  await page.keyboard.press('ControlOrMeta+/')
  await expect(search).toBeFocused()
  await page.keyboard.type('para')
  await palette.getByRole('option', { name: /Parallel Projection/ }).click()
  await expect(palette).not.toBeVisible()

  // Second use: keyboard only, pointer still parked where it clicked. Chromium
  // re-fires hover on whichever row lands under a still pointer as the list
  // re-ranks; that must not move the selection.
  await page.keyboard.press('ControlOrMeta+/')
  await expect(search).toBeFocused()
  await expect(selected).toContainText('Select')
  await page.keyboard.type('para')
  await expect(selected).not.toContainText('Select')
  const first = (await selected.innerText()).split('\n')[0]
  await page.keyboard.press('ArrowDown')
  const second = (await selected.innerText()).split('\n')[0]
  expect(second).not.toBe(first)
  await page.keyboard.press('ArrowUp')
  await expect(selected).toContainText(first)
  await page.keyboard.press('ArrowDown')
  await expect(selected).toContainText(second)
  await page.keyboard.press('Enter')
  await expect(palette).not.toBeVisible()
  // Enter ran the row the arrows had selected, not the one under the pointer.
  // Assumes the 'para' result set (Tape Measure, Slice, Pan, Parallel
  // Projection); a registry change that alters it should update this map.
  const ids: Record<string, string> = {
    'Tape Measure': 'tool-tape-measure',
    Slice: 'tool-slice',
    Pan: 'tool-pan',
    'Parallel Projection': 'toggle-parallel-projection',
  }
  const recent = JSON.parse((await page.evaluate(() => localStorage.getItem('hew.palette.recent'))) ?? '[]')
  expect(recent[0]).toBe(ids[second])
})

test('palette: clicking dead space inside the dialog keeps focus in the search field', async ({
  page,
}) => {
  const palette = page.getByRole('dialog', { name: 'Command palette' })
  const search = palette.getByRole('textbox', { name: 'Search' })
  await page.keyboard.press('ControlOrMeta+/')
  await expect(search).toBeFocused()
  const box = (await palette.boundingBox())!
  await page.mouse.click(box.x + box.width - 10, box.y + 8)
  await expect(search).toBeFocused()
  await page.keyboard.press('ArrowDown')
  await page.keyboard.press('Enter')
  await expect(palette).not.toBeVisible()
})

// ---------------------------------------------------------------------------
// Welcome screen
// ---------------------------------------------------------------------------

test('welcome screen: appears on a first bare launch and a sample opens end-to-end', async ({
  page,
}) => {
  // The suite-wide storageState seeds the opt-out so every other spec boots
  // straight into the viewport; undo it here to simulate a genuine first launch.
  await page.evaluate(() => localStorage.removeItem('hew.settings.showWelcome'))
  await page.reload()
  await page.waitForFunction(() => window.__hew_test?.isReady() === true, null, {
    timeout: 15_000,
  })

  const dialog = page.getByRole('dialog', { name: /welcome to hew/i })
  await expect(dialog).toBeVisible()

  // Opening a bundled sample exercises the whole path: fetch from the served
  // public/ dir, kernel load, dialog dismissal, scene populated.
  await dialog.getByText('Wall Clock').click()
  await expect(dialog).not.toBeVisible()
  await page.waitForFunction(() => (window.__hew_test?.getObjectCount() ?? 0) > 0, null, {
    timeout: 15_000,
  })
})
