/**
 * What the Part Labels (M5) specs share: the example plugin as a package
 * (whole, or with some of its files swapped), four named parts drawn through
 * the harness, the Print dialog's plugin rows read with real clicks, the
 * refusal toasts a spec saw, and the ledger that says which codes are
 * refusals.
 *
 * Rows of the dialog are found by their words, the way a person finds them;
 * the printing state (pending, pages, blocking) is read once from the host's
 * own snapshot, `window.__hew_test.plugins.printView()`, for the places a
 * person sees only as a spinner.
 */

import { readFileSync, readdirSync, statSync } from 'node:fs'
import { dirname, join, relative, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { expect, type Locator, type Page, type TestInfo } from '@playwright/test'
import { storedZipOf as storedZip } from '../../src/plugins/storedZip'
import { EXAMPLES_DIR, logLines, observe, type Pkg } from './pluginRealm'

const HERE = dirname(fileURLToPath(import.meta.url))
const LEDGER = resolve(HERE, '../../../corpus/refusals/LEDGER.tsv')

export const PLUGIN_ID = 'com.example.part-labels'
/** The name a person reads in English; the manifest carries it as a `$t` key. */
export const PLUGIN_NAME = 'Part Labels'
/** The German name, from locales/de.json. */
export const PLUGIN_NAME_DE = 'Teile-Etiketten'

function* filesUnder(dir: string): Generator<string> {
  for (const name of readdirSync(dir)) {
    const path = join(dir, name)
    if (statSync(path).isDirectory()) yield* filesUnder(path)
    else yield path
  }
}

/** `plugins/examples/part-labels/` as a `.hewplugin`, with `files` replaced by path (null drops one). */
export function partLabelsPackage(files: Record<string, string | null> = {}): Pkg {
  const dir = join(EXAMPLES_DIR, 'part-labels')
  const entries: Record<string, Uint8Array> = {}
  for (const file of filesUnder(dir)) entries[relative(dir, file).split('\\').join('/')] = readFileSync(file)
  for (const [path, text] of Object.entries(files)) {
    if (text === null) delete entries[path]
    else entries[path] = Buffer.from(text, 'utf8')
  }
  return { buffer: Buffer.from(storedZip(entries)), id: PLUGIN_ID, name: PLUGIN_NAME }
}

/** The package with a `locales/de.json` that is a JSON array, not an object: the catalog the host must ignore (playtest 26). */
export const partLabelsWithBrokenGerman = (): Pkg => partLabelsPackage({ 'locales/de.json': '[]\n' })

// ------------------------------------------------------------ the document

/** Sizes of the four parts drawn by `makeNamedParts`, in metres, so one is the widest. */
const PART_SIZES: [number, number][] = [
  [0.72, 0.3],
  [0.6, 0.3],
  [0.6, 0.1],
  [0.72, 0.02],
]
export const PART_NAMES = ['Left side', 'Shelf', 'Top rail', 'Back panel']

type TestHarness = {
  drawBox(a: number[], b: number[], h: number): string
  getObjectIds(): string[]
  setNodeName(kind: string, id: string, name: string | null): void
  plugins?: { printView(): PrintView | null }
}


/** Four boxes in the open, blank model, each named. Returns the names in order. */
export async function makeNamedParts(page: Page, names: string[] = PART_NAMES): Promise<string[]> {
  for (let i = 0; i < names.length; i++) {
    const [w, d] = PART_SIZES[i] ?? [0.3, 0.3]
    const x0 = i * 1.0
    await page.evaluate(
      ([x, width, depth]) => (window as unknown as { __hew_test: TestHarness }).__hew_test.drawBox([x, 0, 0], [x + width, depth, 0], 0.02),
      [x0, w, d] as const,
    )
  }
  const ids = await page.evaluate(() => (window as unknown as { __hew_test: TestHarness }).__hew_test.getObjectIds())
  expect(ids.length, 'one object per part').toBe(names.length)
  for (let i = 0; i < names.length; i++) {
    await page.evaluate(([id, n]) => (window as unknown as { __hew_test: TestHarness }).__hew_test.setNodeName('object', id, n), [ids[i]!, names[i]!] as const)
  }
  return names
}

// ------------------------------------------------------------------ rows

export interface PrintRowView {
  key: string
  text: string
  checked: boolean
  disabled: boolean
  status: string
  spinner: boolean
  /** Why the row's pages do not print the way its set asks (M5 P10), or null. */
  note: string | null
}
export interface PrintView {
  rows: PrintRowView[]
  pages: unknown[]
  blocking: string | null
  drawingPagesBox: 'hidden' | 'on' | 'off'
  cutListBox: 'saved' | 'on' | 'off'
  /** The orientation a checked set imposes on the job and that set's row text (P9), or null. */
  orientation: { value: 'portrait' | 'landscape'; by: string } | null
}

/** The host's own snapshot of the plugin print rows (see the module note). */
export const printView = (page: Page): Promise<PrintView | null> =>
  page.evaluate(() => (window as unknown as { __hew_test: TestHarness }).__hew_test.plugins?.printView() ?? null) as Promise<PrintView | null>

/** Opens File > Print… with real clicks and returns the dialog. */
export async function openPrintFromMenu(page: Page): Promise<Locator> {
  await page.getByTestId('menu-bar').getByRole('button', { name: 'File' }).click()
  await page.getByText('Print…', { exact: true }).click()
  const dialog = page.getByRole('dialog', { name: 'Print Layout' })
  await expect(dialog).toBeVisible()
  return dialog
}

/** Checkbox of a plugin page set, by the row text the dialog shows ("Labels (Part Labels)"). */
export const rowCheck = (dialog: Locator, pageName: string): Locator =>
  dialog.getByRole('checkbox', { name: `${pageName} (${PLUGIN_NAME})` })

/** The whole row for a page set: its checkbox, status and option fields. */
export const rowOf = (dialog: Locator, pageName: string): Locator =>
  dialog.locator('[data-testid^="extra-row-"]', { hasText: `${pageName} (${PLUGIN_NAME})` })

export const drawingPagesBox = (dialog: Locator): Locator => dialog.getByRole('checkbox', { name: 'Drawing pages' })

/** Clicks a checkbox the way a person does (the label is the target). */
export async function setChecked(locator: Locator, on: boolean): Promise<void> {
  if ((await locator.isChecked()) !== on) await locator.click()
  if (on) await expect(locator).toBeChecked()
  else await expect(locator).not.toBeChecked()
}

/** Types into a plugin option field with the keyboard and leaves it (Tab), so its owner clamps it. */
export async function typeOption(page: Page, field: Locator, value: string): Promise<void> {
  await field.click()
  await page.keyboard.press('ControlOrMeta+A')
  await page.keyboard.type(value)
  await page.keyboard.press('Tab')
}

/** Pages the preview shows: one per page set and drawing page, counted in the DOM. */
export const previewPageCount = (dialog: Locator): Promise<number> => dialog.getByTestId('print-preview-page').count()

// --------------------------------------------------------------- toasts

/** Starts recording every toast Hew shows from now on, in the page. */
export async function watchToasts(page: Page): Promise<void> {
  await page.evaluate(() => {
    const w = window as unknown as { __m5Toasts?: { text: string; at: number }[] }
    w.__m5Toasts = []
    const seen = new WeakSet<Element>()
    const scan = (): void => {
      // The editor's toast has a test id; Shop's toast is a `shop-toast-in`/`-out` box without one.
      document.querySelectorAll('[data-testid="toast"], .shop-toast-in, .shop-toast-out').forEach((el) => {
        if (seen.has(el)) return
        seen.add(el)
        w.__m5Toasts!.push({ text: (el.textContent ?? '').trim(), at: Date.now() })
      })
    }
    scan()
    new MutationObserver(scan).observe(document.body, { childList: true, subtree: true })
  })
}

export const toastsSeen = (page: Page): Promise<string[]> =>
  page.evaluate(() => ((window as unknown as { __m5Toasts?: { text: string }[] }).__m5Toasts ?? []).map((t) => t.text))

/** The ledger's refusal names and their classes (`corpus/refusals/LEDGER.tsv`). */
export function ledgerClasses(): Map<string, string> {
  const out = new Map<string, string>()
  for (const line of readFileSync(LEDGER, 'utf8').split('\n')) {
    if (line.startsWith('#') || line.trim() === '') continue
    const cols = line.split('\t')
    if (cols[0] === 'name') continue
    out.set(cols[0]!, cols[3] ?? '')
  }
  return out
}

export interface RefusalSeen {
  code: string
  cls: string
  line: string
}

/**
 * The refusal toasts of this test. A toast is a refusal when a warning or
 * error in the app log names a ledger code, since the toast reads in plain
 * words and the code stays in the log line (DEVELOPMENT.md). Toasts with no
 * such line are kept as text for the report.
 */
export async function refusalsSeen(page: Page, info: TestInfo): Promise<{ toasts: string[]; refusals: RefusalSeen[] }> {
  const toasts = await toastsSeen(page)
  const refusals: RefusalSeen[] = []
  if (toasts.length > 0) {
    const ledger = ledgerClasses()
    for (const line of await logLines(page)) {
      if (line.level !== 'warn' && line.level !== 'error') continue
      for (const [code, cls] of ledger) {
        if (new RegExp(`\\b${code}\\b`).test(line.message)) refusals.push({ code, cls, line: line.message })
      }
    }
  }
  observe(info, 'toasts-seen', { toasts, refusals })
  return { toasts, refusals }
}

/** Fails the test on any refusal toast it saw. Call at the end of every spec. */
export async function expectNoRefusalToast(page: Page, info: TestInfo): Promise<void> {
  const { refusals } = await refusalsSeen(page, info)
  expect(refusals, 'refusal toasts seen in this test').toEqual([])
}

/** Page text, lower-cased, for words the spec must not find. */
export const bodyText = (page: Page): Promise<string> => page.evaluate(() => document.body.innerText)

// ------------------------------------------------------------ saved setting

/** The saved Print setting `cutList` in `localStorage` (`hew.settings.print`); false when nothing is saved. */
export const savedCutList = (page: Page): Promise<boolean> =>
  page.evaluate(() => {
    const raw = window.localStorage.getItem('hew.settings.print')
    return raw === null ? false : Boolean((JSON.parse(raw) as { cutList?: unknown }).cutList)
  })
