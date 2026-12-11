import { expect, test, type BrowserContext, type Locator, type Page, type TestInfo } from '@playwright/test'
import { readFileSync } from 'node:fs'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { isProductionShape, requiresPreview, WALL_SKIP } from './helpers/preview'
import { bootWithPlugins, closeSettings, EXAMPLES_DIR, installPackage, observe, type Pkg } from './helpers/pluginRealm'
import {
  PART_NAMES,
  PLUGIN_ID,
  PLUGIN_NAME,
  drawingPagesBox,
  expectNoRefusalToast,
  makeNamedParts,
  openPrintFromMenu,
  partLabelsPackage,
  previewPageCount,
  printView,
  rowOf,
  setChecked,
  toastsSeen,
  typeOption,
  watchToasts,
} from './helpers/partLabels'
import { installFileStore, nextSave, openShop, saveAsViaMenu, waitStateIn, type FileStore } from './helpers/pluginStage'

/**
 * Section 8 of M5-FOLLOWUP-PLAN (the acceptance playtest for print
 * orientation, the drawing-pages default, the option limits and the select
 * width), automated for the rows marked Web or Both. Each row's test step
 * asserts the observable the plan gives for that row and nothing more.
 * Real clicks, keys and typing. The host's print snapshot is read where a
 * person sees only a spinner or a page: the page items and the lock.
 *
 * Rows 2, 6, 10, 15 (dialog and Shop) and 18 write screenshots to the test
 * output folder. Row 22 is manual and row 17 is Desktop only; neither is here.
 */

test.setTimeout(240_000)

const PAGE_LABELS = 'Labels'
const PAGE_DIAGRAM = 'Cutting diagram'
const PAGE_WIDE = 'Wide labels'
const LABEL_ROW = `${PAGE_LABELS} (${PLUGIN_NAME})`
const DIAGRAM_ROW = `${PAGE_DIAGRAM} (${PLUGIN_NAME})`
const WIDE_ROW = `${PAGE_WIDE} (${PLUGIN_NAME})`
const LOCK_BY_LABELS = `Set by ${LABEL_ROW}`
const LOCK_BY_WIDE = `Set by ${WIDE_ROW}`

const EXAMPLE_MANIFEST = join(EXAMPLES_DIR, 'part-labels', 'hew-plugin.json')
const EXAMPLE_EN = join(EXAMPLES_DIR, 'part-labels', 'locales', 'en.json')
const LEDGER = fileURLToPath(new URL('../../corpus/refusals/LEDGER.tsv', import.meta.url))

type Manifest = { contributes: { printPages: Record<string, any>[] } }

const exampleManifest = (): Manifest => JSON.parse(readFileSync(EXAMPLE_MANIFEST, 'utf8')) as Manifest
const exampleEn = (): Record<string, string> => JSON.parse(readFileSync(EXAMPLE_EN, 'utf8')) as Record<string, string>

/** Boots with the plugin installed and four named parts, with the toast watch on. */
async function setUp(page: Page, pkg: Pkg = partLabelsPackage()): Promise<FileStore> {
  const store = await installFileStore(page)
  await bootWithPlugins(page)
  await installPackage(page, pkg)
  await closeSettings(page)
  await makeNamedParts(page, PART_NAMES)
  await watchToasts(page)
  return store
}

/** The Orientation control: the pressed chip's words, and how many chips take input. */
async function orientationOf(dialog: Locator): Promise<{ pressed: string; enabled: number }> {
  const seg = dialog.getByTestId('print-orientation')
  const pressed = ((await seg.locator('button[aria-pressed="true"]').textContent()) ?? '').trim()
  const enabled = await seg.locator('button:not([disabled])').count()
  return { pressed, enabled }
}

/** The checkbox of a page set, by its exact row text (the Wide row's text contains the Labels row's). */
const exactCheck = (dialog: Locator, pageName: string): Locator => dialog.getByRole('checkbox', { name: `${pageName} (${PLUGIN_NAME})`, exact: true })

const orientationNote = (dialog: Locator): Locator => dialog.getByTestId('print-orientation-note')

async function waitPages(dialog: Locator, row: string): Promise<void> {
  await expect(rowOf(dialog, row)).toContainText(/[1-9]\d* pages?/, { timeout: 30_000 })
}

/** The text of every plugin page item in the host's snapshot. */
async function pageTexts(page: Page): Promise<string[]> {
  const view = await printView(page)
  return JSON.stringify(view?.pages ?? []).match(/"text":"[^"]*"/g)?.map((s) => s.slice(8, -1)) ?? []
}

/** The paper the job is sent, as the label text reads it: A4 or Letter in whole millimeters. */
async function paperWords(dialog: Locator): Promise<string> {
  const selected = ((await dialog.getByLabel('Paper', { exact: true }).locator('option:checked').textContent()) ?? '').trim()
  return /letter/i.test(selected) ? '216 × 279' : '210 × 297'
}

/** The MediaBox of every page in saved PDF bytes, as width and height. */
function mediaBoxes(bytes: Buffer): { w: number; h: number }[] {
  const re = /\/MediaBox\s*\[\s*([-\d.]+)\s+([-\d.]+)\s+([-\d.]+)\s+([-\d.]+)\s*\]/g
  return [...bytes.toString('latin1').matchAll(re)].map((m) => ({ w: Number(m[3]) - Number(m[1]), h: Number(m[4]) - Number(m[2]) }))
}

/** Rows 1 to 9: one dialog, opened and closed as the playtest does, the lock, the drawing pages box and the paper debug. */
test('rows 1-9: the orientation lock, the drawing pages box and the paper debug follow the checked sets', async ({ page }, info) => {
  test.skip(isProductionShape, `${WALL_SKIP}needs the Plugins switch and an installed plugin`)
  await setUp(page)

  let dialog!: Locator

  await test.step('row 1: Open Print with nothing checked: Orientation as saved and enabled, no note, no drawing pages box', async () => {
    dialog = await openPrintFromMenu(page)
    await expect.poll(() => orientationOf(dialog)).toEqual({ pressed: 'Auto', enabled: 3 })
    await expect(orientationNote(dialog)).toHaveCount(0)
    await expect(drawingPagesBox(dialog)).toHaveCount(0)
  })

  await test.step('row 2: Set Orientation to Auto, check Labels: portrait, locked, note, drawing pages box visible and off', async () => {
    await dialog.getByTestId('print-orientation').getByRole('button', { name: 'Auto', exact: true }).click()
    await setChecked(exactCheck(dialog, PAGE_LABELS), true)
    await expect(dialog).toHaveAttribute('data-orientation', 'portrait')
    await expect.poll(() => orientationOf(dialog)).toEqual({ pressed: 'Portrait', enabled: 0 })
    await expect(orientationNote(dialog)).toHaveText(LOCK_BY_LABELS)
    await expect(drawingPagesBox(dialog)).toBeVisible()
    await expect(drawingPagesBox(dialog)).not.toBeChecked()
    await waitPages(dialog, PAGE_LABELS)
    await dialog.screenshot({ path: info.outputPath('row-02-dialog.png') })
  })

  await test.step('row 3: Debug "paper": the label page reads the paper it was sent, then Debug back to none', async () => {
    const words = await paperWords(dialog)
    const debug = rowOf(dialog, PAGE_LABELS).getByRole('combobox', { name: 'Debug', exact: true })
    await debug.selectOption({ label: 'Paper size' })
    await expect.poll(() => pageTexts(page), { timeout: 30_000 }).toContain(`paper ${words}`)
    await debug.selectOption({ label: 'None' })
    await waitPages(dialog, PAGE_LABELS)
  })

  await test.step('row 4: Drawing pages on, check Cutting diagram: the drawing page comes first, portrait stays', async () => {
    await setChecked(drawingPagesBox(dialog), true)
    await setChecked(exactCheck(dialog, PAGE_DIAGRAM), true)
    await waitPages(dialog, PAGE_DIAGRAM)
    await expect(dialog.getByTestId('print-preview-page').first()).toBeVisible({ timeout: 30_000 })
    const firstTile = await dialog.getByTestId('print-preview-page').first().getAttribute('data-tile')
    expect(firstTile ?? '', 'the first page is Hew\'s drawing page, not a plugin page').not.toContain(PLUGIN_ID)
    await expect(dialog).toHaveAttribute('data-orientation', 'portrait')
  })

  await test.step('row 5: Mode Scaled, then Standard: portrait in both', async () => {
    const mode = dialog.getByTestId('print-mode')
    await mode.getByRole('button', { name: 'Scaled', exact: true }).click()
    await expect(dialog).toHaveAttribute('data-orientation', 'portrait')
    await mode.getByRole('button', { name: 'Standard', exact: true }).click()
    await expect(dialog).toHaveAttribute('data-orientation', 'portrait')
  })

  await test.step('row 6: uncheck Labels, Cutting diagram left: Orientation enabled on Auto, landscape, drawing pages on, no note', async () => {
    await setChecked(exactCheck(dialog, PAGE_LABELS), false)
    await expect.poll(() => orientationOf(dialog)).toEqual({ pressed: 'Auto', enabled: 3 })
    await expect(dialog).toHaveAttribute('data-orientation', 'landscape')
    await expect(drawingPagesBox(dialog)).toBeVisible()
    await expect(drawingPagesBox(dialog)).toBeChecked()
    await expect(orientationNote(dialog)).toHaveCount(0)
    await dialog.screenshot({ path: info.outputPath('row-06-dialog.png') })
  })

  await test.step('row 7: check Labels again: Drawing pages off, Cutting diagram stays checked, Orientation locked to Portrait', async () => {
    await setChecked(exactCheck(dialog, PAGE_LABELS), true)
    await expect(drawingPagesBox(dialog)).not.toBeChecked()
    await expect(exactCheck(dialog, PAGE_DIAGRAM)).toBeChecked()
    await expect.poll(() => orientationOf(dialog)).toEqual({ pressed: 'Portrait', enabled: 0 })
    await expect(orientationNote(dialog)).toHaveText(LOCK_BY_LABELS)
  })

  await test.step('row 8: close and reopen: on the first frame with rows, Drawing pages off and Orientation locked to Portrait', async () => {
    await page.keyboard.press('Escape')
    await expect(dialog).toBeHidden()
    dialog = await openPrintFromMenu(page)
    await expect(drawingPagesBox(dialog)).not.toBeChecked()
    await expect.poll(() => orientationOf(dialog)).toEqual({ pressed: 'Portrait', enabled: 0 })
  })

  await test.step('row 9: uncheck everything, close, reopen: no box, Orientation on Auto and enabled', async () => {
    await setChecked(exactCheck(dialog, PAGE_LABELS), false)
    await setChecked(exactCheck(dialog, PAGE_DIAGRAM), false)
    await page.keyboard.press('Escape')
    await expect(dialog).toBeHidden()
    dialog = await openPrintFromMenu(page)
    await expect(drawingPagesBox(dialog)).toHaveCount(0)
    await expect.poll(() => orientationOf(dialog)).toEqual({ pressed: 'Auto', enabled: 3 })
  })

  await expectNoRefusalToast(page, info)
})

/** Row 10: a third set on landscape after Labels; the first checked set governs and the other row says so. */
test('row 10: Labels governs portrait over Wide labels, and the Wide row carries the note; unchecking Labels hands landscape to Wide labels', async ({ page }, info) => {
  test.skip(isProductionShape, `${WALL_SKIP}needs the Plugins switch and an installed plugin`)
  const manifest = exampleManifest()
  const labels = manifest.contributes.printPages[0]!
  manifest.contributes.printPages.push({
    id: 'labels-wide',
    label: { $t: 'page.wide' },
    count: labels.count,
    page: labels.page,
    area: 'paper',
    orientation: 'landscape',
    options: labels.options,
  })
  const en = { ...exampleEn(), 'page.wide': PAGE_WIDE }
  await setUp(
    page,
    partLabelsPackage({
      'hew-plugin.json': JSON.stringify(manifest, null, 2),
      'locales/en.json': JSON.stringify(en, null, 2),
    }),
  )
  const dialog = await openPrintFromMenu(page)
  await dialog.getByTestId('print-orientation').getByRole('button', { name: 'Auto', exact: true }).click()

  await setChecked(exactCheck(dialog, PAGE_LABELS), true)
  await setChecked(exactCheck(dialog, PAGE_WIDE), true)
  await expect(dialog).toHaveAttribute('data-orientation', 'portrait')
  await expect.poll(() => orientationOf(dialog)).toEqual({ pressed: 'Portrait', enabled: 0 })
  await expect(orientationNote(dialog)).toHaveText(LOCK_BY_LABELS)
  await expect(rowOf(dialog, PAGE_WIDE)).toContainText(`Prints in portrait, set by ${LABEL_ROW}`)
  await waitPages(dialog, PAGE_WIDE)
  await dialog.screenshot({ path: info.outputPath('row-10-dialog.png') })

  await setChecked(exactCheck(dialog, PAGE_LABELS), false)
  await expect(dialog).toHaveAttribute('data-orientation', 'landscape')
  await expect.poll(() => orientationOf(dialog)).toEqual({ pressed: 'Landscape', enabled: 0 })
  await expect(orientationNote(dialog)).toHaveText(LOCK_BY_WIDE)
  await expect(rowOf(dialog, PAGE_WIDE)).not.toContainText('Prints in portrait')
  await expectNoRefusalToast(page, info)
})

/** Rows 11 to 14: Debug "bad" keeps the lock; the Start field follows the Columns limit and is clamped. */
test('rows 11-14: Debug "bad" keeps the lock; Start position follows Columns 2 (max 16) and stays clamped', async ({ page }, info) => {
  test.skip(isProductionShape, `${WALL_SKIP}needs the Plugins switch and an installed plugin`)
  await setUp(page)
  const dialog = await openPrintFromMenu(page)
  const row = rowOf(dialog, PAGE_LABELS)
  const start = row.getByLabel('Start position', { exact: true })
  const columns = row.getByRole('combobox', { name: 'Columns', exact: true })
  const debug = row.getByRole('combobox', { name: 'Debug', exact: true })

  await test.step('row 11: only Labels checked, Debug "bad": the row says it could not make pages, the lock holds, nothing changes in two seconds', async () => {
    await dialog.getByTestId('print-orientation').getByRole('button', { name: 'Auto', exact: true }).click()
    await setChecked(exactCheck(dialog, PAGE_LABELS), true)
    await waitPages(dialog, PAGE_LABELS)
    await debug.selectOption({ label: 'Bad' })
    await expect(row).toContainText(`${PLUGIN_NAME} could not make these pages`, { timeout: 30_000 })
    await expect.poll(() => orientationOf(dialog)).toEqual({ pressed: 'Portrait', enabled: 0 })
    const before = JSON.stringify(await printView(page))
    await page.waitForTimeout(2_000)
    expect(JSON.stringify(await printView(page)), 'the snapshot does not change over two seconds').toBe(before)
    await expect.poll(() => orientationOf(dialog)).toEqual({ pressed: 'Portrait', enabled: 0 })
  })

  await test.step('row 12: Start 20 with 3 columns, then 2 columns: Start shows 16 and its max is 16', async () => {
    await debug.selectOption({ label: 'None' })
    await waitPages(dialog, PAGE_LABELS)
    await typeOption(page, start, '20')
    await expect(start).toHaveValue('20')
    await columns.selectOption({ label: '2' })
    await expect(start).toHaveValue('16')
    await expect(start).toHaveAttribute('max', '16')
  })

  await test.step('row 13: 3 columns again: Start shows 20', async () => {
    await columns.selectOption({ label: '3' })
    await expect(start).toHaveValue('20')
  })

  await test.step('row 14: 2 columns, type 99 and leave: Start shows 16; 3 columns: still 16', async () => {
    await columns.selectOption({ label: '2' })
    await typeOption(page, start, '99')
    await expect(start).toHaveValue('16')
    await columns.selectOption({ label: '3' })
    await expect(start).toHaveValue('16')
  })

  await expectNoRefusalToast(page, info)
})

/** Row 16: Save PDF with Labels checked and Drawing pages on: every MediaBox is portrait. */
test('row 16: Save PDF with Labels and Drawing pages on writes every page portrait', async ({ page }, info) => {
  test.skip(isProductionShape, `${WALL_SKIP}needs the Plugins switch and an installed plugin`)
  const store = await setUp(page)
  const dialog = await openPrintFromMenu(page)
  await dialog.getByTestId('print-orientation').getByRole('button', { name: 'Auto', exact: true }).click()
  await setChecked(exactCheck(dialog, PAGE_LABELS), true)
  await setChecked(drawingPagesBox(dialog), true)
  await waitPages(dialog, PAGE_LABELS)
  const expected = await previewPageCount(dialog)

  await nextSave(page, 'part-labels-row16.pdf')
  await dialog.getByTestId('print-save-pdf').click()
  await expect(page.locator('[data-status=saved]')).toBeVisible({ timeout: 60_000 })
  const written = store.files.get('part-labels-row16.pdf')
  expect(written, 'the PDF written through the save picker').toBeDefined()
  const boxes = mediaBoxes(Buffer.from(written!))
  observe(info, 'row-16-mediaboxes', { expected, boxes })
  expect(boxes.length, 'one MediaBox per page').toBe(expected)
  for (const b of boxes) expect(b.h, 'every page is portrait').toBeGreaterThan(b.w)
  await expectNoRefusalToast(page, info)
})

// ----------------------------------------------------------- Shop Mode

test.describe('Shop Mode', () => {
  requiresPreview('plugins')
  test.use({
    viewport: { width: 390, height: 844 },
    hasTouch: true,
    isMobile: true,
  })

  /**
   * Row 15 (P24 amendment): in the dialog a 30-character choice is whole on a
   * select that takes its own line, and a 40-character one keeps that width and
   * is whole in the `title`; the short Debug select stays beside its label.
   * Shop's print sheet shows the 30-character label whole; with the 40-character
   * one its select keeps that width and the whole label is in its `title`.
   */
  test('row 15: long Columns labels in the dialog and in Shop\'s print sheet', async ({ browser, page, context }, info) => {
    test.skip(isProductionShape, `${WALL_SKIP}needs the Plugins switch and an installed plugin`)
    await page.setViewportSize({ width: 1280, height: 800 })
    const thirty = '2 Wide Columns (A4 Warehouses)'
    const long = 'Two columns, for the longest part names.'
    expect(thirty.length, 'Tiny\'s case is 30 characters').toBe(30)
    expect(long.length, 'the label is 40 characters').toBe(40)

    // The dialog with the 30-character label, in a context of its own so the
    // second install below is a first install.
    const thirtyContext = await browser.newContext({ viewport: { width: 1280, height: 800 }, hasTouch: true })
    const thirtyPage = await thirtyContext.newPage()
    const short = { ...exampleEn(), 'columns.2': thirty }
    const thirtyStore = await setUp(thirtyPage, partLabelsPackage({ 'locales/en.json': JSON.stringify(short, null, 2) }))
    let dialog = await openPrintFromMenu(thirtyPage)
    await setChecked(exactCheck(dialog, PAGE_LABELS), true)
    await waitPages(dialog, PAGE_LABELS)
    let select = rowOf(dialog, PAGE_LABELS).getByRole('combobox', { name: 'Columns', exact: true })
    await select.selectOption({ label: thirty })
    await expect(select).toHaveValue('2')
    const fit = await measureSelect(select)
    observe(info, 'row-15-dialog-select-30', fit)
    expect(fit.below, 'the select is on its own line under its label').toBe(true)
    expect(Math.abs(fit.width - fit.rowWidth), 'the select is as wide as the field row').toBeLessThanOrEqual(1)
    expect(fit.width, 'the select is wider than 160 px').toBeGreaterThan(160)
    expect(fit.text, 'the label fits inside the select').toBeLessThanOrEqual(fit.room)
    const debug = await measureSelect(rowOf(dialog, PAGE_LABELS).getByRole('combobox', { name: 'Debug', exact: true }))
    observe(info, 'row-15-dialog-select-debug', debug)
    expect(debug.below, 'the short Debug select stays beside its label').toBe(false)
    await dialog.screenshot({ path: info.outputPath('row-15-dialog-30.png') })
    await thirtyPage.keyboard.press('Escape')
    await expect(dialog).toBeHidden()
    await expectNoRefusalToast(thirtyPage, info)

    // Shop's print sheet with the same 30-character label, at phone size.
    await saveAsViaMenu(thirtyPage, 'Cabinet.hew')
    expect(thirtyStore.saved).toContain('Cabinet.hew')
    const thirtyShop = await openInShop(thirtyContext, thirtyStore)
    await thirtyShop.setViewportSize({ width: 390, height: 844 })
    await watchToasts(thirtyShop)
    const thirtySheet = await openShopPrint(thirtyShop)
    await setChecked(thirtySheet.getByRole('checkbox', { name: LABEL_ROW }), true)
    const thirtyShopSelect = rowOf(thirtySheet, PAGE_LABELS).getByRole('combobox', { name: 'Columns', exact: true })
    await thirtyShopSelect.selectOption({ label: thirty })
    await expect(thirtyShopSelect).toHaveValue('2')
    const thirtyShopFit = await measureSelect(thirtyShopSelect)
    observe(info, 'row-15-shop-select-30', thirtyShopFit)
    expect(thirtyShopFit.below, 'the select is on its own line under its label in Shop').toBe(true)
    expect(Math.abs(thirtyShopFit.width - thirtyShopFit.rowWidth), 'the select is as wide as the field row in Shop').toBeLessThanOrEqual(1)
    expect(thirtyShopFit.width, 'the select is wider than 160 px in Shop').toBeGreaterThan(160)
    expect(thirtyShopFit.text, 'the label fits inside Shop\'s select').toBeLessThanOrEqual(thirtyShopFit.room)
    await thirtySheet.screenshot({ path: info.outputPath('row-15-shop-30.png') })
    await expectNoRefusalToast(thirtyShop, info)
    await thirtyContext.close()

    // The dialog with the 40-character label: the text may be cut.
    const en = { ...exampleEn(), 'columns.2': long }
    const store = await setUp(page, partLabelsPackage({ 'locales/en.json': JSON.stringify(en, null, 2) }))
    dialog = await openPrintFromMenu(page)
    await setChecked(exactCheck(dialog, PAGE_LABELS), true)
    await waitPages(dialog, PAGE_LABELS)
    select = rowOf(dialog, PAGE_LABELS).getByRole('combobox', { name: 'Columns', exact: true })
    await select.selectOption({ label: long })
    await expect(select).toHaveValue('2')
    const cut = await measureSelect(select)
    observe(info, 'row-15-dialog-select-40', cut)
    expect(Math.abs(cut.width - fit.width), 'the same width as with 30 characters').toBeLessThanOrEqual(1)
    expect(cut.below, 'the select is on its own line under its label').toBe(true)
    expect(Math.abs(cut.width - cut.rowWidth), 'the select is as wide as the field row').toBeLessThanOrEqual(1)
    expect(cut.width, 'the select is wider than 160 px').toBeGreaterThan(160)
    expect(cut.text, 'the label fits inside the select').toBeLessThanOrEqual(cut.room)
    await expect(select).toHaveAttribute('title', long)
    await dialog.screenshot({ path: info.outputPath('row-15-dialog-40.png') })
    await page.keyboard.press('Escape')
    await expect(dialog).toBeHidden()
    await expectNoRefusalToast(page, info)

    // Shop's print sheet, on the saved model, at phone size.
    await saveAsViaMenu(page, 'Cabinet.hew')
    expect(store.saved).toContain('Cabinet.hew')
    const shop = await openInShop(context, store)
    await watchToasts(shop)
    const sheet = await openShopPrint(shop)
    await setChecked(sheet.getByRole('checkbox', { name: LABEL_ROW }), true)
    const shopSelect = rowOf(sheet, PAGE_LABELS).getByRole('combobox', { name: 'Columns', exact: true })
    await shopSelect.selectOption({ label: long })
    await sheet.screenshot({ path: info.outputPath('row-15-shop.png') })
    const shopCut = await measureSelect(shopSelect)
    observe(info, 'row-15-shop-select', shopCut)
    expect(Math.abs(shopCut.width - thirtyShopFit.width), 'the select has the same width as with 30 characters').toBeLessThanOrEqual(1)
    await expect(shopSelect).toHaveAttribute('title', long)
    await expectNoRefusalToast(shop, info)
  })

  /** Row 18: Shop's print sheet with Labels checked: the one line above the rows, Drawing pages off, portrait PDF. */
  test('row 18: Shop print sheet says Portrait, set by Labels; Drawing pages off; the saved pages are portrait', async ({ page, context }, info) => {
    test.skip(isProductionShape, `${WALL_SKIP}needs the Plugins switch and an installed plugin`)
    await page.setViewportSize({ width: 1280, height: 800 })
    const store = await setUp(page)
    await saveAsViaMenu(page, 'Cabinet.hew')
    expect(store.saved).toContain('Cabinet.hew')

    const shop = await openInShop(context, store)
    await watchToasts(shop)
    const sheet = await openShopPrint(shop)
    await setChecked(sheet.getByRole('checkbox', { name: LABEL_ROW }), true)
    await expect(sheet.getByTestId('print-orientation-note')).toHaveText(`Portrait, set by ${LABEL_ROW}`)
    await expect(drawingPagesBox(sheet)).toBeVisible()
    await expect(drawingPagesBox(sheet)).not.toBeChecked()
    await waitPages(sheet, PAGE_LABELS)
    await sheet.screenshot({ path: info.outputPath('row-18-shop-sheet.png') })

    const download = shop.waitForEvent('download')
    await sheet.getByRole('button', { name: 'Save PDF…' }).tap()
    const bytes = readFileSync(await (await download).path())
    const boxes = mediaBoxes(bytes)
    observe(info, 'row-18-mediaboxes', boxes)
    expect(boxes.length).toBeGreaterThan(0)
    for (const b of boxes) expect(b.h, 'every saved page is portrait').toBeGreaterThan(b.w)
    await expectNoRefusalToast(shop, info)
  })
})

/** Row 19: a paper set declared without orientation never locks, never notes, and Auto is portrait by D24. */
test('row 19: a paper set without orientation takes no lock and no note; Drawing pages off; Auto is portrait', async ({ page }, info) => {
  test.skip(isProductionShape, `${WALL_SKIP}needs the Plugins switch and an installed plugin`)
  const manifest = exampleManifest()
  delete manifest.contributes.printPages[0]!.orientation
  await setUp(page, partLabelsPackage({ 'hew-plugin.json': JSON.stringify(manifest, null, 2) }))
  const dialog = await openPrintFromMenu(page)
  await setChecked(exactCheck(dialog, PAGE_LABELS), true)
  await waitPages(dialog, PAGE_LABELS)
  await expect.poll(() => orientationOf(dialog)).toEqual({ pressed: 'Auto', enabled: 3 })
  await expect(orientationNote(dialog)).toHaveCount(0)
  await expect(drawingPagesBox(dialog)).not.toBeChecked()
  await expect(dialog).toHaveAttribute('data-orientation', 'portrait')
  await expectNoRefusalToast(page, info)
})

/** Row 23: with no plugin installed (the production shape), no plugin rows, no note, Orientation enabled, Save PDF still saves. */
test('row 23: with no plugin, the Print dialog has no plugin rows or note, Orientation is enabled, and Save PDF saves', async ({ page }, info: TestInfo) => {
  const store = await installFileStore(page)
  await page.goto('/')
  await page.waitForFunction(() => (window as unknown as { __hew_test?: { isReady(): boolean } }).__hew_test?.isReady() === true, null, { timeout: 90_000 })
  await watchToasts(page)
  await makeNamedParts(page, PART_NAMES)
  const dialog = await openPrintFromMenu(page)
  await expect(dialog.getByRole('checkbox', { name: LABEL_ROW })).toHaveCount(0)
  await expect(dialog.getByTestId('extra-page-rows')).toHaveCount(0)
  await expect(orientationNote(dialog)).toHaveCount(0)
  await expect.poll(() => orientationOf(dialog)).toEqual({ pressed: 'Auto', enabled: 3 })

  await nextSave(page, 'part-labels-row23.pdf')
  await dialog.getByTestId('print-save-pdf').click()
  await expect(page.locator('[data-status=saved]')).toBeVisible({ timeout: 60_000 })
  expect(store.files.get('part-labels-row23.pdf'), 'Save PDF writes a file').toBeDefined()
  await expectNoRefusalToast(page, info)
})

/** Row 24: a labels set with orientation and area "drawing" is refused in the Install dialog's status; code and class from the ledger row. */
test('row 24: a set with orientation on a drawing area is refused in the Install dialog status; manifest_malformed (environment)', async ({ page }, info) => {
  test.skip(isProductionShape, `${WALL_SKIP}needs the Plugins switch`)
  await bootWithPlugins(page)
  const manifest = exampleManifest()
  manifest.contributes.printPages[0]!.area = 'drawing'
  const pkg = partLabelsPackage({ 'hew-plugin.json': JSON.stringify(manifest, null, 2) })
  await page.locator('input[type=file][aria-label="Plugin package"]').setInputFiles({
    name: `${pkg.id}.hewplugin`,
    mimeType: 'application/octet-stream',
    buffer: pkg.buffer,
  })
  const alert = page.getByRole('dialog', { name: 'Settings' }).getByRole('alert')
  await expect(alert).toBeVisible({ timeout: 15_000 })
  const shown = await alert.innerText()
  observe(info, 'row-24-refusal', shown)
  await expect(page.getByRole('dialog', { name: `Install ${pkg.name}?` })).toHaveCount(0)

  // The web build writes no log line for an install refusal and the harness
  // cannot read the install call's result, so the code is the ledger row's
  // whose text covers what the status says.
  expect(shown).toMatch(/not a valid manifest: .*orientation/)
  const row = readFileSync(LEDGER, 'utf8').split('\n').find((l) => l.includes('orientation') && l.includes('drawing-area set'))
  const [code, , , cls] = (row ?? '').split('\t')
  observe(info, 'row-24-code-from-ledger', { code, cls })
  expect(code, 'the ledger row whose text matches').toBe('manifest_manifest_malformed')
  expect(cls, 'the ledger class').toBe('environment')
  expect(await toastsSeen(page), 'no toast for an install refusal').toEqual([])
})

// ------------------------------------------------------------ helpers

/**
 * A select's layout, and the width of its selected label in the select's own
 * font against the room inside it (padding off, 24 px for the arrow). A native
 * select's `scrollWidth` can equal its `clientWidth` while its text is cut.
 */
function measureSelect(select: Locator): Promise<{ width: number; rowWidth: number; below: boolean; text: number; room: number }> {
  return select.evaluate((node) => {
    const el = node as HTMLSelectElement
    const label = el.closest('label')!
    const style = getComputedStyle(el)
    const ctx = document.createElement('canvas').getContext('2d')!
    ctx.font = `${style.fontStyle} ${style.fontWeight} ${style.fontSize} ${style.fontFamily}`
    const words = document.createRange()
    words.selectNode(label.firstChild!)
    const box = el.getBoundingClientRect()
    return {
      width: box.width,
      rowWidth: label.getBoundingClientRect().width,
      below: box.top >= words.getBoundingClientRect().bottom - 1,
      text: ctx.measureText(el.options[el.selectedIndex]!.text).width,
      room: el.clientWidth - parseFloat(style.paddingLeft) - parseFloat(style.paddingRight) - 24,
    }
  })
}

async function openInShop(context: BrowserContext, store: FileStore): Promise<Page> {
  const { page: shop } = await openShop(context)
  await waitStateIn(shop, 'shop', PLUGIN_ID, 'enabled', 60_000)
  const bytes = store.files.get('Cabinet.hew')!
  expect(await shop.evaluate((b) => window.__hew_shop_test!.load(b), bytes)).toBe(true)
  return shop
}

/** Opens Shop's document menu > Print… with taps, and returns the print sheet. */
async function openShopPrint(shop: Page): Promise<Locator> {
  await shop.getByRole('button', { name: /^document menu/i }).tap()
  await shop.getByRole('button', { name: /^print…$/i }).tap()
  const sheet = shop.getByRole('dialog', { name: 'Print Layout' })
  await expect(sheet).toBeVisible()
  return sheet
}
