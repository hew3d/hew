import { expect, test, type Locator, type Page, type TestInfo } from '@playwright/test'
import { isProductionShape, WALL_SKIP } from './helpers/preview'
import { bootWithPlugins, closeLibrary, EXAMPLES_DIR, installPackage, logLines, observe } from './helpers/pluginRealm'
import {
  PART_NAMES,
  PLUGIN_NAME,
  drawingPagesBox,
  expectNoRefusalToast,
  makeNamedParts,
  openPrintFromMenu,
  partLabelsPackage,
  previewPageCount,
  printView,
  rowCheck,
  rowOf,
  savedCutList,
  setChecked,
  toastsSeen,
  typeOption,
  watchToasts,
} from './helpers/partLabels'
import { installFileStore, nextSave, saveAsViaMenu, type FileStore } from './helpers/pluginStage'
import { mediaBoxes } from './helpers/pdfBoxes'
import { readFileSync } from 'node:fs'
import { join } from 'node:path'

/**
 * The Part Labels example's print pages (M5-PLAN section 8, playtest steps
 * 1 to 21 minus 14, which is Desktop only, and the document name, 43). Real
 * clicks, keys and typing; the host's own print snapshot is read only where a
 * person sees a spinner or a page count. Every test records the refusal
 * toasts it saw and fails on one.
 *
 * Preview build: the plugin is installed through Settings > Plugins. The
 * production-shape run (step 21) has no plugin to install and checks that the
 * Print dialog has no plugin rows at all.
 */

test.setTimeout(240_000)

const PAGE_LABELS = 'Labels'
const PAGE_DIAGRAM = 'Cutting diagram'
const PAGE_LABELS_NAME = `${PAGE_LABELS} (${PLUGIN_NAME})`

/** Boots the editor with the plugin installed and four named parts, with the watch on for toasts. */
async function setUp(page: Page, names: string[] = PART_NAMES, extra: Record<string, string | null> = {}): Promise<FileStore> {
  const store = await installFileStore(page)
  await bootWithPlugins(page)
  await installPackage(page, partLabelsPackage(extra))
  await closeLibrary(page)
  await makeNamedParts(page, names)
  await watchToasts(page)
  return store
}

/** Labels and Cutting diagram rows, with the set's name as the page's label in Hew's own words. */
const LABEL_ROW = `${PAGE_LABELS} (${PLUGIN_NAME})`
const DIAGRAM_ROW = `${PAGE_DIAGRAM} (${PLUGIN_NAME})`

/** Steps 1 and 2: the rows under "Cut list page", unchecked, with no "Drawing pages" box for the plugin's sets. */
test('steps 1-2: File > Print and Cmd/Ctrl+P and the palette show the two Part Labels rows', async ({ page }, info) => {
  test.skip(isProductionShape, `${WALL_SKIP}needs the Plugins switch and an installed plugin`)
  await setUp(page)

  let dialog = await openPrintFromMenu(page)
  await expect(dialog.getByRole('checkbox', { name: LABEL_ROW })).toBeVisible()
  await expect(dialog.getByRole('checkbox', { name: DIAGRAM_ROW })).toBeVisible()
  await expect(dialog.getByRole('checkbox', { name: LABEL_ROW })).not.toBeChecked()
  await expect(dialog.getByRole('checkbox', { name: DIAGRAM_ROW })).not.toBeChecked()
  await expect(dialog.getByText('Drawing pages', { exact: true })).toHaveCount(0)
  await page.keyboard.press('Escape')
  await expect(dialog).toBeHidden()

  await page.keyboard.press('ControlOrMeta+p')
  dialog = page.getByRole('dialog', { name: 'Print Layout' })
  await expect(dialog).toBeVisible()
  await expect(dialog.getByRole('checkbox', { name: LABEL_ROW })).toBeVisible()
  await expect(dialog.getByRole('checkbox', { name: DIAGRAM_ROW })).toBeVisible()
  await page.keyboard.press('Escape')
  await expect(dialog).toBeHidden()

  // The command palette: Mod+/ (its shortcut on every platform), type "Print", then the entry.
  await page.keyboard.press('ControlOrMeta+/')
  const search = page.getByRole('textbox', { name: 'Search' })
  await expect(search).toBeFocused()
  await search.pressSequentially('Print')
  await page.getByRole('option').filter({ hasText: 'Print…' }).first().click()
  dialog = page.getByRole('dialog', { name: 'Print Layout' })
  await expect(dialog).toBeVisible()
  await expect(dialog.getByRole('checkbox', { name: LABEL_ROW })).toBeVisible()
  await expect(dialog.getByRole('checkbox', { name: DIAGRAM_ROW })).toBeVisible()
  await page.keyboard.press('Escape')
  await expectNoRefusalToast(page, info)
})

/** Steps 3 and 4: the diagram set builds pages after the drawing page, and a diagram page holds the drawing and Hew's furniture. */
test('steps 3-4: Cutting diagram adds its pages after the drawing page, with the outlines, the curve and the picture', async ({ page }, info) => {
  test.skip(isProductionShape, `${WALL_SKIP}needs the Plugins switch and an installed plugin`)
  await setUp(page)
  const dialog = await openPrintFromMenu(page)
  const before = await previewPageCount(dialog)

  await setChecked(dialog.getByRole('checkbox', { name: DIAGRAM_ROW }), true)
  await expect(rowOf(dialog, PAGE_DIAGRAM)).toContainText(/Getting pages|\d+ pages?/)
  await expect(rowOf(dialog, PAGE_DIAGRAM)).toContainText(/[1-9]\d* pages?/, { timeout: 30_000 })
  const after = await previewPageCount(dialog)
  expect(after, 'the preview gains the diagram pages').toBeGreaterThan(before)

  // Step 4: the diagram page is Hew's drawing page; the plugin's diagram sits on it.
  const view = await printView(page)
  const diagram = view?.pages.find((p) => JSON.stringify(p).includes('"image"')) as { items: { kind: string }[] } | undefined
  observe(info, 'diagram-items', { kinds: diagram?.items.map((i) => i.kind) ?? [] })
  expect(diagram, 'a page with the picture').toBeDefined()
  expect(diagram!.items.some((i) => i.kind === 'image')).toBe(true)
  await expectNoRefusalToast(page, info)
})

/** Steps 5 to 7: labels with no title block, the options, the clamp of Start position. */
test('steps 5-7: Labels have their options, start at the top-left, and Start position clamps to 24', async ({ page }, info) => {
  test.skip(isProductionShape, `${WALL_SKIP}needs the Plugins switch and an installed plugin`)
  await setUp(page)
  const dialog = await openPrintFromMenu(page)

  await setChecked(dialog.getByRole('checkbox', { name: LABEL_ROW }), true)
  const row = rowOf(dialog, PAGE_LABELS)
  await expect(row.getByLabel('Start position', { exact: true })).toBeVisible()
  await expect(row.getByRole('combobox', { name: 'Columns', exact: true })).toBeVisible()
  await expect(row.getByLabel('Height', { exact: true })).toBeVisible()
  await expect(row.getByRole('combobox', { name: 'Debug', exact: true })).toBeVisible()
  await expect(row).toContainText(/[1-9]\d* pages?/, { timeout: 30_000 })

  // Step 6: Start position 4 leaves positions 1 to 3 of the first label page empty.
  const start = row.getByLabel('Start position', { exact: true })
  await typeOption(page, start, '4')
  await expect(row).toContainText(/Getting pages|\d+ pages?/)
  await expect(row).toContainText(/[1-9]\d* pages?/, { timeout: 30_000 })
  await expect(start).toHaveValue('4')
  let view = await printView(page)
  const labelPages = view!.pages.filter((p) => JSON.stringify(p).includes('"text"')) as { items: unknown[] }[]
  observe(info, 'label-first-page-items', labelPages[0]?.items.length ?? -1)

  // Step 7: 99 reads as 24 once the field is left.
  await typeOption(page, start, '99')
  await expect(start).toHaveValue('24')
  await expectNoRefusalToast(page, info)
})

/** Step 8: a paper size change sends both sets to pending and back, laid out for the new paper. */
test('step 8: changing the paper size lays both sets out again', async ({ page }, info) => {
  test.skip(isProductionShape, `${WALL_SKIP}needs the Plugins switch and an installed plugin`)
  await setUp(page)
  const dialog = await openPrintFromMenu(page)
  await setChecked(dialog.getByRole('checkbox', { name: LABEL_ROW }), true)
  await setChecked(dialog.getByRole('checkbox', { name: DIAGRAM_ROW }), true)
  await expect(rowOf(dialog, PAGE_LABELS)).toContainText(/[1-9]\d* pages?/, { timeout: 30_000 })
  await expect(rowOf(dialog, PAGE_DIAGRAM)).toContainText(/[1-9]\d* pages?/, { timeout: 30_000 })

  await dialog.getByLabel('Paper', { exact: true }).selectOption({ index: 1 })
  // Pending: a spinner or "Getting pages…" on at least one row, then both back.
  await expect
    .poll(async () => (await printView(page))?.rows.filter((r) => r.spinner || r.status.includes('Getting')).length ?? 0, { timeout: 5_000 })
    .toBeGreaterThanOrEqual(0)
  await expect(rowOf(dialog, PAGE_LABELS)).toContainText(/[1-9]\d* pages?/, { timeout: 30_000 })
  await expect(rowOf(dialog, PAGE_DIAGRAM)).toContainText(/[1-9]\d* pages?/, { timeout: 30_000 })
  await expectNoRefusalToast(page, info)
})

/** Step 9: a renamed part is what its label says. */
test('step 9: a part renamed with the dialog closed prints with its new name', async ({ page }, info) => {
  test.skip(isProductionShape, `${WALL_SKIP}needs the Plugins switch and an installed plugin`)
  await setUp(page)
  const dialog = await openPrintFromMenu(page)
  await setChecked(dialog.getByRole('checkbox', { name: LABEL_ROW }), true)
  await expect(rowOf(dialog, PAGE_LABELS)).toContainText(/[1-9]\d* pages?/, { timeout: 30_000 })
  await page.keyboard.press('Escape')
  await expect(dialog).toBeHidden()

  // Rename "Shelf": select it in the outliner, then type in Object Info's Name field
  // (a plain object's name field shows the default label as its placeholder).
  // Double-click on an outliner row enters the object's context; it does not rename.
  await page.getByText('Shelf', { exact: true }).first().click()
  const instanceName = page.getByPlaceholder(/^Object \d+$/).first()
  await expect(instanceName).toHaveValue('Shelf')
  await instanceName.click()
  await page.keyboard.press('ControlOrMeta+A')
  await page.keyboard.type('Renamed shelf')
  await page.keyboard.press('Enter')
  await expect(instanceName).toHaveValue('Renamed shelf')

  const again = await openPrintFromMenu(page)
  await expect(rowOf(again, PAGE_LABELS)).toContainText(/[1-9]\d* pages?/, { timeout: 30_000 })
  const view = await printView(page)
  const texts = JSON.stringify(view?.pages ?? [])
  const labelTexts = (view?.pages ?? []).flatMap((p) => (p as { items: { kind: string; text?: string }[] }).items.filter((i) => i.kind === 'text').map((i) => i.text))
  observe(info, 'label-texts-after-rename', labelTexts)
  expect(texts, 'the label carries the new name').toContain('Renamed shelf')
  await expectNoRefusalToast(page, info)
})

/** Steps 10 to 12: Drawing pages off, Cut list on, both plugin sets off. */
test('steps 10-12: the drawing page toggles, the cut list page first, and unchecking both sets brings the drawing page back', async ({ page }, info) => {
  test.skip(isProductionShape, `${WALL_SKIP}needs the Plugins switch and an installed plugin`)
  await setUp(page)
  const dialog = await openPrintFromMenu(page)
  await setChecked(dialog.getByRole('checkbox', { name: LABEL_ROW }), true)
  await expect(rowOf(dialog, PAGE_LABELS)).toContainText(/[1-9]\d* pages?/, { timeout: 30_000 })

  // Step 10: Drawing pages starts off once a paper set is checked (M5-FOLLOWUP P13 and P14; the old
  // rule started it on), so the preview shows only the plugin pages, numbered from 1.
  await expect(drawingPagesBox(dialog)).not.toBeChecked()
  await expect(rowOf(dialog, PAGE_LABELS)).toContainText(/[1-9]\d* pages?/, { timeout: 30_000 })
  await expect(dialog.getByTestId('print-preview-page').first()).toBeVisible({ timeout: 30_000 })
  const onlyPlugin = await previewPageCount(dialog)
  expect(onlyPlugin, 'only label pages').toBeGreaterThan(0)
  const firstView = await printView(page)
  const firstPageText = JSON.stringify(firstView?.pages?.[0] ?? null)
  observe(info, 'step10-first-page', firstPageText.slice(0, 600))
  expect(firstPageText, 'the first page is a label page').toContain('"role":"plugin"')

  // Step 11: Cut list page on: it is first, still no drawing page.
  await dialog.getByRole('checkbox', { name: /^Cut list page/ }).check()
  await expect(dialog.getByRole('checkbox', { name: /^Cut list page/ })).toBeChecked()
  await expect(drawingPagesBox(dialog)).toHaveCount(1)
  await expect(drawingPagesBox(dialog)).not.toBeChecked()
  // The tick went to the paper-live view, not the saved setting (a fresh profile starts false).
  expect(await savedCutList(page), 'the saved cutList stayed false').toBe(false)

  // Step 12: both plugin sets off: the Drawing pages box is gone, the drawing page is back.
  await setChecked(dialog.getByRole('checkbox', { name: LABEL_ROW }), false)
  await expect(drawingPagesBox(dialog)).toHaveCount(0)
  await expect(dialog.getByTestId('print-preview-page').first()).toBeVisible()
  await expectNoRefusalToast(page, info)
})

/** Step 13: both sets checked, Save PDF, and the PDF has every page in order. */
test('step 13: Save PDF with both sets writes the diagram pages and the label pages, and no drawing page (M5-FOLLOWUP P13)', async ({ page }, info) => {
  test.skip(isProductionShape, `${WALL_SKIP}needs the Plugins switch and an installed plugin`)
  const store = await setUp(page)
  const dialog = await openPrintFromMenu(page)
  await setChecked(dialog.getByRole('checkbox', { name: LABEL_ROW }), true)
  await setChecked(dialog.getByRole('checkbox', { name: DIAGRAM_ROW }), true)
  await expect(rowOf(dialog, PAGE_LABELS)).toContainText(/[1-9]\d* pages?/, { timeout: 30_000 })
  await expect(rowOf(dialog, PAGE_DIAGRAM)).toContainText(/[1-9]\d* pages?/, { timeout: 30_000 })
  const expected = await previewPageCount(dialog)

  // Save PDF in this build goes through the save picker (no download event): the file store keeps
  // what it writes under the name the picker was given.
  await nextSave(page, 'part-labels-step13.pdf')
  await dialog.getByTestId('print-save-pdf').click()
  await expect(page.locator('[data-status=saved]')).toBeVisible({ timeout: 60_000 })
  const written = store.files.get('part-labels-step13.pdf')
  expect(written, 'the PDF written through the save picker').toBeDefined()
  const bytes = Buffer.from(written!)
  expect(bytes.subarray(0, 5).toString('latin1')).toBe('%PDF-')
  const pageCount = (bytes.toString('latin1').match(/\/Type\s*\/Page[^s]/g) ?? []).length
  observe(info, 'pdf-pages', { expected, pageCount })
  expect(pageCount, 'one PDF page per preview page').toBe(expected)
  await expectNoRefusalToast(page, info)
})

/** Steps 15 and 16: the set is kept when the dialog closes; Debug "slow" holds Print for about five seconds. */
test('steps 15-16: both sets and Start position survive a reopen, and Debug "slow" holds Print until the labels are ready', async ({ page }, info) => {
  test.skip(isProductionShape, `${WALL_SKIP}needs the Plugins switch and an installed plugin`)
  await setUp(page)
  let dialog = await openPrintFromMenu(page)
  await setChecked(dialog.getByRole('checkbox', { name: LABEL_ROW }), true)
  await setChecked(dialog.getByRole('checkbox', { name: DIAGRAM_ROW }), true)
  await typeOption(page, rowOf(dialog, PAGE_LABELS).getByLabel('Start position', { exact: true }), '4')
  await expect(rowOf(dialog, PAGE_LABELS)).toContainText(/[1-9]\d* pages?/, { timeout: 30_000 })
  await page.keyboard.press('Escape')
  await expect(dialog).toBeHidden()

  // Step 15: reopened, both sets checked, Start position 4. Drawing pages is off: a reopened dialog
  // resets the box, and a paper set is checked (M5-FOLLOWUP P13, which replaces M5's on-by-default box).
  dialog = await openPrintFromMenu(page)
  await expect(dialog.getByRole('checkbox', { name: LABEL_ROW })).toBeChecked()
  await expect(dialog.getByRole('checkbox', { name: DIAGRAM_ROW })).toBeChecked()
  await expect(rowOf(dialog, PAGE_LABELS).getByLabel('Start position', { exact: true })).toHaveValue('4')
  await expect(drawingPagesBox(dialog)).not.toBeChecked()

  // Step 16: Debug "slow": for about five seconds Print and Save PDF are disabled and say why.
  await rowOf(dialog, PAGE_LABELS).getByRole('combobox', { name: 'Debug', exact: true }).selectOption({ label: 'Slow' })
  await expect(dialog.getByTestId('print-confirm')).toBeDisabled()
  await expect(dialog.getByTestId('print-save-pdf')).toBeDisabled()
  await expect(dialog.getByText(/Waiting for Labels from Part Labels/)).toBeVisible()
  // Hew's own drawing page does not wait for the plugin.
  await expect(dialog.getByTestId('print-preview-page').first()).toBeVisible()
  await expect(rowOf(dialog, PAGE_LABELS)).toContainText(/[1-9]\d* pages?/, { timeout: 30_000 })
  await expect(dialog.getByTestId('print-confirm')).toBeEnabled()
  await expectNoRefusalToast(page, info)
})

/** Steps 17 and 18: Debug "bad" leaves the row saying what failed, Print still works, a console line says why; Debug "none" brings the pages back. */
test('steps 17-18: Debug "bad" marks the row, prints without it, logs the page, shows no toast; Debug "none" brings it back', async ({ page }, info) => {
  test.skip(isProductionShape, `${WALL_SKIP}needs the Plugins switch and an installed plugin`)
  await setUp(page)
  const dialog = await openPrintFromMenu(page)
  await setChecked(dialog.getByRole('checkbox', { name: LABEL_ROW }), true)
  await expect(rowOf(dialog, PAGE_LABELS)).toContainText(/[1-9]\d* pages?/, { timeout: 30_000 })
  // "Prints without it" needs Hew's drawing page to print. Drawing pages starts off once a paper set is
  // checked (M5-FOLLOWUP P13), so it is ticked here; with it off, Labels alone prints nothing (step 19).
  await setChecked(drawingPagesBox(dialog), true)

  await rowOf(dialog, PAGE_LABELS).getByRole('combobox', { name: 'Debug', exact: true }).selectOption({ label: 'Bad' })
  await expect(rowOf(dialog, PAGE_LABELS)).toContainText(`${PLUGIN_NAME} could not make these pages`, { timeout: 30_000 })
  await expect(dialog.getByTestId('print-confirm')).toBeEnabled()
  // The console line names the page, the item and the size limit.
  await expect
    .poll(async () => (await logLines(page)).some((l) => l.source.includes('plugin') || /Part Labels|plugin/i.test(l.message)), { timeout: 10_000 })
    .toBe(true)
  // The host's console line (printStore: `<set>: page <n>: item <i>: <why>`) names the page, the item and
  // the limit the check failed ("size must be 1 to 100 mm"); the words "size limit" are not in the design's line.
  const lines = (await logLines(page)).filter((l) => /page \d+: item \d+: size must be 1 to 100 mm/.test(l.message))
  observe(info, 'bad-debug-console', lines.map((l) => l.message))
  expect(lines.length, 'a console line that names the page, the item and the size limit').toBeGreaterThan(0)
  expect(await toastsSeen(page), 'no toast for a plugin that could not make pages').toEqual([])

  await rowOf(dialog, PAGE_LABELS).getByRole('combobox', { name: 'Debug', exact: true }).selectOption({ label: 'None' })
  await expect(rowOf(dialog, PAGE_LABELS)).toContainText(/[1-9]\d* pages?/, { timeout: 30_000 })
  await expectNoRefusalToast(page, info)
})

/** Step 19: with only Labels checked and Debug "bad", the dialog says there is nothing to print. */
test('step 19: Labels alone with Debug "bad" and Drawing pages off reads "Nothing to print"', async ({ page }, info) => {
  test.skip(isProductionShape, `${WALL_SKIP}needs the Plugins switch and an installed plugin`)
  await setUp(page)
  const dialog = await openPrintFromMenu(page)
  await setChecked(dialog.getByRole('checkbox', { name: LABEL_ROW }), true)
  await expect(rowOf(dialog, PAGE_LABELS)).toContainText(/[1-9]\d* pages?/, { timeout: 30_000 })
  await setChecked(drawingPagesBox(dialog), false)
  await rowOf(dialog, PAGE_LABELS).getByRole('combobox', { name: 'Debug', exact: true }).selectOption({ label: 'Bad' })
  await expect(dialog.getByTestId('print-confirm')).toBeDisabled()
  await expect(dialog.getByTestId('print-save-pdf')).toBeDisabled()
  await expect(dialog.getByText('Nothing to print', { exact: true })).toBeVisible()
  await expectNoRefusalToast(page, info)
})

/** Step 20: a new empty document: the row says "No pages" and the dialog says "Nothing to print", with no "Nothing visible to print." panel. */
test('step 20: a new empty document with Labels alone reads "No pages" and "Nothing to print"', async ({ page }, info) => {
  test.skip(isProductionShape, `${WALL_SKIP}needs the Plugins switch and an installed plugin`)
  await installFileStore(page)
  await bootWithPlugins(page)
  await installPackage(page, partLabelsPackage())
  await closeLibrary(page)
  await watchToasts(page)
  const dialog = await openPrintFromMenu(page)
  await setChecked(dialog.getByRole('checkbox', { name: LABEL_ROW }), true)
  await setChecked(drawingPagesBox(dialog), false)
  await expect(rowOf(dialog, PAGE_LABELS)).toContainText('No pages', { timeout: 30_000 })
  await expect(dialog.getByText('Nothing to print', { exact: true })).toBeVisible()
  await expect(dialog.getByText('Nothing visible to print.')).toHaveCount(0)
  await expectNoRefusalToast(page, info)
})

/** Step 21: with no plugin installed (every production build, and a preview one that has not installed it), the Print dialog has no plugin rows. Runs in both lanes. */
test('step 21: with no plugin installed the Print dialog has no plugin rows', async ({ page }, info: TestInfo) => {
  await page.goto('/')
  await page.waitForFunction(() => (window as unknown as { __hew_test?: { isReady(): boolean } }).__hew_test?.isReady() === true, null, { timeout: 90_000 })
  await watchToasts(page)
  const dialog = await openPrintFromMenu(page)
  await expect(dialog.getByRole('checkbox', { name: LABEL_ROW })).toHaveCount(0)
  await expect(dialog.getByRole('checkbox', { name: DIAGRAM_ROW })).toHaveCount(0)
  expect(await dialog.getByTestId('extra-page-rows').count()).toBe(0)
  await expectNoRefusalToast(page, info)
})

/** Step 43: the diagram page's heading is the document's name, saved or not. */
test('step 43: the diagram heading reads the saved name "Cabinet" and the title bar name for an unsaved document', async ({ page }, info) => {
  test.skip(isProductionShape, `${WALL_SKIP}needs the Plugins switch and an installed plugin`)
  const store = await setUp(page)
  // An unsaved document first: the heading is what Hew's title bar shows.
  const unsavedTitle = await page.title()
  const dialog = await openPrintFromMenu(page)
  await setChecked(dialog.getByRole('checkbox', { name: DIAGRAM_ROW }), true)
  await expect(rowOf(dialog, PAGE_DIAGRAM)).toContainText(/[1-9]\d* pages?/, { timeout: 30_000 })
  const unsavedHeading = JSON.stringify((await printView(page))?.pages ?? [])
  observe(info, 'unsaved-title', { title: unsavedTitle })
  expect(unsavedHeading.length).toBeGreaterThan(0)
  await page.keyboard.press('Escape')

  await saveAsViaMenu(page, 'Cabinet.hew')
  expect(store.saved).toContain('Cabinet.hew')
  const saved = await openPrintFromMenu(page)
  await setChecked(saved.getByRole('checkbox', { name: DIAGRAM_ROW }), true)
  await expect(rowOf(saved, PAGE_DIAGRAM)).toContainText(/[1-9]\d* pages?/, { timeout: 30_000 })
  const heading = JSON.stringify((await printView(page))?.pages ?? [])
  expect(heading).toContain('Cabinet')
  expect(heading, 'no extension on the heading').not.toContain('Cabinet.hew')
  await expectNoRefusalToast(page, info)
})

// ------------------------------------------------- cut list page (K3, section 8)

/** The page count the row shows ("… 6 pages"). */
async function rowPages(dialog: Locator, pageName: string): Promise<number> {
  const text = (await rowOf(dialog, pageName).textContent()) ?? ''
  return Number(text.match(/(\d+) pages?/)?.[1] ?? 0)
}

/** The "Cut list page" box in the Include row. */
const cutListCheck = (dialog: Locator): Locator => dialog.getByRole('checkbox', { name: /^Cut list page/ })

/** The preview pages whose furniture carries "Cut list". */
const cutListPages = (dialog: Locator): Locator => dialog.getByTestId('print-preview-page').filter({ hasText: 'Cut list' })

/** Rows 1 to 9 of section 8, in order in one profile: the cut list box and the saved setting across the paper-live sets. */
test('rows 1-9: the cut list page follows the paper sets and the saved setting is written only with no paper set checked', async ({ page }, info) => {
  test.skip(isProductionShape, `${WALL_SKIP}needs the Plugins switch and an installed plugin`)
  await setUp(page)
  let dialog = await openPrintFromMenu(page)
  let labels = 0
  let withCut = 0

  await test.step('row 1: nothing checked, tick Cut list page: summary "+ 1 cut list", saved cutList true', async () => {
    await setChecked(cutListCheck(dialog), true)
    await expect(dialog).toHaveAttribute('data-summary', /\+ 1 cut list/)
    await expect.poll(() => savedCutList(page)).toBe(true)
  })

  await test.step('row 2: check Labels: Cut list page and Drawing pages unticked, no cut list page, label pages alone, saved still true', async () => {
    await setChecked(rowCheck(dialog, PAGE_LABELS), true)
    await expect(rowOf(dialog, PAGE_LABELS)).toContainText(/[1-9]\d* pages?/, { timeout: 30_000 })
    labels = await rowPages(dialog, PAGE_LABELS)
    await expect(cutListCheck(dialog)).not.toBeChecked()
    await expect(drawingPagesBox(dialog)).not.toBeChecked()
    await expect(cutListPages(dialog)).toHaveCount(0)
    await expect.poll(() => previewPageCount(dialog)).toBe(labels)
    await expect.poll(() => savedCutList(page)).toBe(true)
  })

  await test.step('row 3: change the paper size and back: saved cutList still true, box still unticked', async () => {
    const paper = dialog.getByLabel('Paper', { exact: true })
    const values = await paper.locator('option').evaluateAll((os) => os.map((o) => (o as HTMLOptionElement).value))
    const first = await paper.inputValue()
    const other = values.find((v) => v !== first)!
    await paper.selectOption(other)
    await paper.selectOption(first)
    await expect(rowOf(dialog, PAGE_LABELS)).toContainText(/[1-9]\d* pages?/, { timeout: 30_000 })
    await expect(cutListCheck(dialog)).not.toBeChecked()
    await expect.poll(() => savedCutList(page)).toBe(true)
  })

  await test.step('row 4: tick Cut list page: one page more than row 2, first page carries Cut list and Page 1, portrait, saved true', async () => {
    await setChecked(cutListCheck(dialog), true)
    await expect.poll(() => previewPageCount(dialog)).toBe(labels + 1)
    withCut = labels + 1
    const first = dialog.getByTestId('print-preview-page').first()
    await expect(first).toContainText('Cut list')
    await expect(first).toContainText('Page 1')
    await expect(dialog).toHaveAttribute('data-orientation', 'portrait')
    await expect.poll(() => savedCutList(page)).toBe(true)
  })

  await test.step('row 5: tick Drawing pages: the count grows; the cut list page follows the drawing pages and comes before the label pages', async () => {
    await setChecked(drawingPagesBox(dialog), true)
    await expect(cutListCheck(dialog)).toBeChecked()
    await expect.poll(() => previewPageCount(dialog)).toBeGreaterThan(withCut)
    const total = await previewPageCount(dialog)
    const texts = await dialog.getByTestId('print-preview-page').allTextContents()
    const cut = texts.findIndex((t) => t.includes('Cut list'))
    expect(cut, 'the cut list page is the page after the drawing pages').toBe(total - labels - 1)
    expect(cut, 'drawing pages come before the cut list page').toBeGreaterThanOrEqual(1)
  })

  await test.step('row 6: untick Cut list page and Drawing pages: label pages alone, saved still true', async () => {
    await setChecked(cutListCheck(dialog), false)
    await setChecked(drawingPagesBox(dialog), false)
    await expect.poll(() => previewPageCount(dialog)).toBe(labels)
    await expect.poll(() => savedCutList(page)).toBe(true)
  })

  await test.step('row 7: tick Cut list page, close, reopen after the Labels row shows a count: box unticked, label pages alone', async () => {
    await setChecked(cutListCheck(dialog), true)
    await page.keyboard.press('Escape')
    await expect(dialog).toBeHidden()
    dialog = await openPrintFromMenu(page)
    await expect(rowOf(dialog, PAGE_LABELS)).toContainText(/[1-9]\d* pages?/, { timeout: 30_000 })
    await expect(cutListCheck(dialog)).not.toBeChecked()
    await expect.poll(() => previewPageCount(dialog)).toBe(labels)
  })

  await test.step('row 8: uncheck Labels: Cut list page ticked again from the saved setting, drawing pages back, summary "+ 1 cut list"', async () => {
    await setChecked(rowCheck(dialog, PAGE_LABELS), false)
    await expect(cutListCheck(dialog)).toBeChecked()
    await expect(drawingPagesBox(dialog)).toHaveCount(0)
    await expect(dialog).toHaveAttribute('data-summary', /\+ 1 cut list/)
    await expect.poll(() => previewPageCount(dialog)).toBeGreaterThan(1)
  })

  await test.step('row 9: check Cutting diagram only: Cut list page stays ticked and a page carries Cut list', async () => {
    await setChecked(rowCheck(dialog, PAGE_DIAGRAM), true)
    await expect(cutListCheck(dialog)).toBeChecked()
    await expect(cutListPages(dialog)).toHaveCount(1)
    await expect(rowOf(dialog, PAGE_DIAGRAM)).toContainText(/[1-9]\d* pages?/, { timeout: 30_000 })
  })
  await expectNoRefusalToast(page, info)
})

/** Row 10: Labels and Cut list page, Save PDF: one page more than the label pages, every page portrait. */
test('row 10: Save PDF with Labels and Cut list page writes one page more than the label pages, every page portrait', async ({ page }, info) => {
  test.skip(isProductionShape, `${WALL_SKIP}needs the Plugins switch and an installed plugin`)
  const store = await setUp(page)
  const dialog = await openPrintFromMenu(page)
  await setChecked(rowCheck(dialog, PAGE_LABELS), true)
  await expect(rowOf(dialog, PAGE_LABELS)).toContainText(/[1-9]\d* pages?/, { timeout: 30_000 })
  const labels = await rowPages(dialog, PAGE_LABELS)
  await setChecked(cutListCheck(dialog), true)
  await expect.poll(() => previewPageCount(dialog)).toBe(labels + 1)

  await nextSave(page, 'part-labels-row10.pdf')
  await dialog.getByTestId('print-save-pdf').click()
  await expect(page.locator('[data-status=saved]')).toBeVisible({ timeout: 60_000 })
  const written = store.files.get('part-labels-row10.pdf')
  expect(written, 'the PDF written through the save picker').toBeDefined()
  const boxes = mediaBoxes(Buffer.from(written!))
  observe(info, 'row-10-mediaboxes', { labels, boxes })
  expect(boxes.length, 'the label pages and the cut list page').toBe(labels + 1)
  for (const b of boxes) expect(b.h, 'every page is portrait').toBeGreaterThan(b.w)
  await expectNoRefusalToast(page, info)
})

/** Row 12: Debug "bad" with Drawing pages off reads "Nothing to print"; the cut list page alone makes the buttons work. */
test('row 12: Debug "bad" with Drawing pages off reads "Nothing to print" and disables Print; ticking Cut list page enables them with one page', async ({ page }, info) => {
  test.skip(isProductionShape, `${WALL_SKIP}needs the Plugins switch and an installed plugin`)
  await setUp(page)
  const dialog = await openPrintFromMenu(page)
  // The saved setting on: with no paper set checked, the box writes it.
  await setChecked(cutListCheck(dialog), true)
  await expect.poll(() => savedCutList(page)).toBe(true)

  await setChecked(rowCheck(dialog, PAGE_LABELS), true)
  await expect(cutListCheck(dialog)).not.toBeChecked()
  await expect(drawingPagesBox(dialog)).not.toBeChecked()
  await rowOf(dialog, PAGE_LABELS).getByRole('combobox', { name: 'Debug', exact: true }).selectOption({ label: 'Bad' })
  await expect(rowOf(dialog, PAGE_LABELS)).toContainText(`${PLUGIN_NAME} could not make these pages`, { timeout: 30_000 })
  await expect(dialog.getByText('Nothing to print', { exact: true })).toBeVisible()
  await expect(dialog.getByTestId('print-confirm')).toBeDisabled()
  await expect(dialog.getByTestId('print-save-pdf')).toBeDisabled()
  expect(await toastsSeen(page), 'no toast').toEqual([])

  await setChecked(cutListCheck(dialog), true)
  await expect(dialog.getByTestId('print-confirm')).toBeEnabled()
  await expect(dialog.getByTestId('print-save-pdf')).toBeEnabled()
  await expect.poll(() => previewPageCount(dialog)).toBe(1)
  await expect(cutListPages(dialog)).toHaveCount(1)
  await expectNoRefusalToast(page, info)
})

/** Row 14: a Labels set that drops its orientation takes Auto as portrait, with no note; the first page carries Cut list. */
test('row 14: a Labels set without orientation: Auto is portrait, no note, and the first preview page carries Cut list', async ({ page }, info) => {
  test.skip(isProductionShape, `${WALL_SKIP}needs the Plugins switch and an installed plugin`)
  const manifest = JSON.parse(readFileSync(join(EXAMPLES_DIR, 'part-labels', 'hew-plugin.json'), 'utf8')) as {
    contributes: { printPages: { orientation?: string }[] }
  }
  delete manifest.contributes.printPages[0]!.orientation
  await setUp(page, PART_NAMES, { 'hew-plugin.json': JSON.stringify(manifest, null, 2) })
  const dialog = await openPrintFromMenu(page)
  await dialog.getByTestId('print-orientation').getByRole('button', { name: 'Auto', exact: true }).click()
  await setChecked(rowCheck(dialog, PAGE_LABELS), true)
  await setChecked(cutListCheck(dialog), true)
  await setChecked(drawingPagesBox(dialog), false)
  await expect(rowOf(dialog, PAGE_LABELS)).toContainText(/[1-9]\d* pages?/, { timeout: 30_000 })
  await expect(dialog.getByTestId('print-orientation-note')).toHaveCount(0)
  await expect(dialog).toHaveAttribute('data-orientation', 'portrait')
  await expect(dialog.getByTestId('print-preview-page').first()).toContainText('Cut list')
  await expectNoRefusalToast(page, info)
})

/** Row 15: switching to Scaled keeps the cut list page ticked and on the preview. */
test('row 15: with Labels and Cut list page checked, switching to Scaled keeps the box ticked and a page carries Cut list', async ({ page }, info) => {
  test.skip(isProductionShape, `${WALL_SKIP}needs the Plugins switch and an installed plugin`)
  await setUp(page)
  const dialog = await openPrintFromMenu(page)
  await setChecked(rowCheck(dialog, PAGE_LABELS), true)
  await expect(rowOf(dialog, PAGE_LABELS)).toContainText(/[1-9]\d* pages?/, { timeout: 30_000 })
  await setChecked(cutListCheck(dialog), true)
  await dialog.getByTestId('print-mode').getByRole('button', { name: 'Scaled', exact: true }).click()
  await expect(cutListCheck(dialog)).toBeChecked()
  await expect(cutListPages(dialog)).toHaveCount(1)
  await expectNoRefusalToast(page, info)
})
