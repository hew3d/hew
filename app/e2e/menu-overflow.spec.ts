import { expect, test, type Locator, type Page } from '@playwright/test'
import { isProductionShape, requiresPreview, WALL_SKIP } from './helpers/preview'
import { boot, bootWithPlugins, closeLibrary, installPackage, observe, waitForState } from './helpers/pluginRealm'
import { PLUGIN_ID, PLUGIN_NAME, makeNamedParts, partLabelsPackage, toastsSeen, watchToasts } from './helpers/partLabels'
import { installFileStore } from './helpers/pluginStage'

/**
 * Menu panels that run off the window (M5 D7, FABLE-A6 section 1). The menu
 * bar's dropdown panel holds every row of a menu. A panel taller than the
 * window must scroll: a wheel over it scrolls it. (Whether the wheel also
 * zooms the model behind is not checked here; the desktop run covers it.) A menu that fits is unchanged. There is no keyboard model for the
 * menus in this change (FABLE-A6 section 3).
 *
 * The panel is the element the menu bar draws with z-index 1000 (MenuBar.tsx
 * DROPDOWN_STYLE). Rows are found by their words; the wheel and the clicks are
 * real pointer events.
 */

requiresPreview('plugins', 'revolve')
test.setTimeout(240_000)

const TOOLS = 'Tools'
const STOP_ROW = 'Stop this plugin'

const menuButton = (page: Page, name: string): Locator => page.getByTestId('menu-bar').getByRole('button', { name, exact: true })

/** The open dropdown panel: the menu bar's element drawn at z-index 1000. */
const panel = (page: Page): Locator => page.locator('[data-testid="menu-bar"] [style*="z-index: 1000"]').first()

/** Whether the row's whole box lies inside the window (its layout box, clipped or not). */
async function inWindow(page: Page, row: Locator): Promise<boolean> {
  const box = await row.boundingBox()
  const vh = page.viewportSize()!.height
  return box !== null && box.y >= 0 && box.y + box.height <= vh
}

/**
 * Wheels over the open panel (just under the Tools trigger, inside the panel)
 * until the row is inside the window. A panel that cannot scroll leaves the
 * row where it is, and the expectation says so.
 */
async function wheelRowIntoWindow(page: Page, row: Locator, trigger: Locator): Promise<void> {
  const tb = await trigger.boundingBox()
  if (tb === null) throw new Error('no menu trigger')
  await page.mouse.move(tb.x + 40, tb.y + tb.height + 30)
  for (let i = 0; i < 40 && !(await inWindow(page, row)); i++) {
    await page.mouse.wheel(0, 120)
  }
  expect(await inWindow(page, row), `"${await row.textContent()}" is brought inside the window by a wheel over the panel`).toBe(true)
  // The wheel scrolls smoothly: let the row stop moving before anyone aims at it.
  let last = (await row.boundingBox())?.y
  for (let i = 0; i < 20; i++) {
    await page.waitForTimeout(100)
    const y = (await row.boundingBox())?.y
    if (y === last) break
    last = y
  }
}

/** A real mouse click at the row's centre, after checking the row is the topmost element there. */
async function clickRowWithMouse(page: Page, row: Locator, label: string): Promise<void> {
  const box = await row.boundingBox()
  if (box === null) throw new Error(`no box for ${label}`)
  const x = box.x + box.width / 2
  const y = box.y + box.height / 2
  const hit = await page.evaluate(([px, py]) => document.elementFromPoint(px, py)?.textContent ?? '', [x, y] as const)
  expect(hit, `the topmost element at the row is "${label}"`).toContain(label)
  await page.mouse.click(x, y)
}

/** Editor at the given size with Part Labels installed and enabled, and four named parts drawn. */
async function setUpWithPlugin(page: Page): Promise<void> {
  await installFileStore(page)
  await bootWithPlugins(page)
  await installPackage(page, partLabelsPackage())
  await closeLibrary(page)
  await makeNamedParts(page)
  await watchToasts(page)
}

test.describe('plugin row in a short window', () => {
  test.use({ viewport: { width: 1280, height: 600 } })

  test('case 1: wheel brings "Stop this plugin" into the window, a mouse click stops the plugin', async ({ page }, info) => {
    test.skip(isProductionShape, `${WALL_SKIP}needs the Plugins switch and an installed plugin`)
    await setUpWithPlugin(page)
    const trigger = menuButton(page, TOOLS)
    await trigger.click()
    const row = panel(page).getByText(STOP_ROW, { exact: true })
    await expect(row).toBeAttached()
    await wheelRowIntoWindow(page, row, trigger)
    await clickRowWithMouse(page, row, STOP_ROW)
    await waitForState(page, PLUGIN_ID, 'crashed', 30_000)
    await expect(page.getByText(`${PLUGIN_NAME} stopped working.`).first()).toBeVisible()
    observe(info, 'stopped-toasts', (await toastsSeen(page)).filter((t) => /stopped working/i.test(t)))
  })

})

test.describe('built-in menu in a short window', () => {
  test.use({ viewport: { width: 1280, height: 400 } })

  test('case 3: the last row of the Tools menu is reachable by wheel and clicked', async ({ page }, info) => {
    test.skip(isProductionShape, `${WALL_SKIP}needs the preview build`)
    await bootWithPlugins(page)
    await closeLibrary(page)
    await watchToasts(page)
    const trigger = menuButton(page, TOOLS)
    await trigger.click()
    const last = panel(page).locator(':scope > div').filter({ hasText: /\S/ }).last()
    const label = (await last.textContent()) ?? ''
    observe(info, 'last-row', label)
    await wheelRowIntoWindow(page, last, trigger)
    await clickRowWithMouse(page, last, label.trim())
    await expect(panel(page), 'the click closes the menu').toHaveCount(0)
  })
})

test.describe('a submenu flyout near the bottom edge', () => {
  test.use({ viewport: { width: 1280, height: 400 } })

  test('case 2: a flyout from a low row shifts up and keeps its full height', async ({ page }, info) => {
    test.skip(isProductionShape, `${WALL_SKIP}needs the preview build`)
    await bootWithPlugins(page)
    await closeLibrary(page)
    const trigger = menuButton(page, TOOLS)
    await trigger.click()
    const row = panel(page).getByText('Shape', { exact: true })
    await wheelRowIntoWindow(page, row, trigger)
    const rb = (await row.boundingBox())!
    await page.mouse.move(rb.x + rb.width / 2, rb.y + rb.height / 2)
    const flyout = page.locator('[data-menu-flyout]')
    await expect(flyout).toHaveCount(1)
    const m = await flyout.evaluate((el) => {
      const r = el.getBoundingClientRect()
      return { top: r.top, bottom: r.bottom, scrollHeight: el.scrollHeight, clientHeight: el.clientHeight, vh: window.innerHeight }
    })
    observe(info, 'flyout-metrics', { ...m, rowTop: rb.y })
    expect(m.top, 'the flyout stays below the window top margin').toBeGreaterThanOrEqual(8)
    expect(m.bottom, 'the flyout ends inside the window bottom margin').toBeLessThanOrEqual(m.vh - 8 + 0.5)
    expect(m.scrollHeight, 'the flyout shows all its rows without scrolling').toBeLessThanOrEqual(m.clientHeight)
    expect(m.top, 'the flyout shifted up from its row').toBeLessThan(rb.y - 4)
  })

  test('case 5: an item of a flyout drawn from an overflowing panel takes a real mouse click', async ({ page }) => {
    test.skip(isProductionShape, `${WALL_SKIP}needs the preview build`)
    await bootWithPlugins(page)
    await closeLibrary(page)
    const trigger = menuButton(page, TOOLS)
    await trigger.click()
    const row = panel(page).getByText('Shape', { exact: true })
    await wheelRowIntoWindow(page, row, trigger)
    const rb = (await row.boundingBox())!
    await page.mouse.move(rb.x + rb.width / 2, rb.y + rb.height / 2)
    const flyout = page.locator('[data-menu-flyout]')
    await expect(flyout).toHaveCount(1)
    const item = flyout.getByText('Revolve', { exact: true })
    const ib = (await item.boundingBox())!
    // Across into the flyout at the row's own height, then up or down inside
    // it. How far the wheel scrolled, and so how high the flyout sits beside
    // its row, depends on how many wheel events fit before the smooth scroll
    // caught up, and a straight line to the item can then cross a sibling row,
    // which closes the flyout.
    await page.mouse.move(ib.x + ib.width / 2, rb.y + rb.height / 2, { steps: 8 })
    await page.mouse.move(ib.x + ib.width / 2, ib.y + ib.height / 2, { steps: 4 })
    await expect(flyout, 'the flyout stays open while the pointer moves into it').toHaveCount(1)
    await clickRowWithMouse(page, item, 'Revolve')
    await expect(page.locator('[data-testid="menu-bar"] [style*="z-index: 1000"]'), 'the click closes the menu').toHaveCount(0)
    await expect(flyout).toHaveCount(0)
  })
})

test.describe('a menu that fits', () => {
  test.use({ viewport: { width: 1280, height: 900 } })

  for (const menu of ['File', 'Draw', 'Help']) test(`case 4: the ${menu} menu has no scrollbar and keeps its size and place`, async ({ page }, info) => {
    test.skip(isProductionShape, `${WALL_SKIP}needs the preview build`)
    await boot(page)
    await menuButton(page, menu).click()
    const metrics = await panel(page).evaluate((el) => {
      // The size the panel had before it scrolled: the same element and rules
      // (DROPDOWN_STYLE, content-box, 180px minimum + 1px borders, no max height),
      // laid out in a copy.
      const copy = el.cloneNode(true) as HTMLElement
      copy.style.boxSizing = 'content-box'
      copy.style.minWidth = '180px'
      copy.style.maxHeight = 'none'
      copy.style.overflowY = 'visible'
      copy.style.visibility = 'hidden'
      copy.style.top = '0'
      copy.style.left = '0'
      el.parentElement!.appendChild(copy)
      const expected = { width: copy.offsetWidth, height: copy.offsetHeight }
      copy.remove()
      const r = el.getBoundingClientRect()
      const anchor = el.parentElement!.getBoundingClientRect()
      return {
        scrollHeight: el.scrollHeight,
        clientHeight: el.clientHeight,
        width: (el as HTMLElement).offsetWidth,
        height: (el as HTMLElement).offsetHeight,
        expected,
        topGap: r.top - anchor.bottom,
        leftGap: r.left - anchor.left,
      }
    })
    observe(info, 'file-menu-metrics', metrics)
    expect(metrics.scrollHeight, 'a menu that fits does not overflow').toBeLessThanOrEqual(metrics.clientHeight)
    expect(metrics.width, 'a menu that fits keeps its width (180px minimum plus the 2px border)').toBe(metrics.expected.width)
    expect(metrics.width).toBeGreaterThanOrEqual(182)
    expect(metrics.height, 'a menu that fits keeps its height').toBe(metrics.expected.height)
    expect(metrics.topGap, 'the panel opens against the bottom of its trigger').toBe(0)
    expect(metrics.leftGap, 'the panel opens at the trigger start').toBe(0)
  })
})
