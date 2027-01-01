import { test, expect, type Page } from '@playwright/test'
import { compareStrings, havePdftoppm, launchReferenceBrowser, oracleRequired, rasterizePage, threshold, maskSmallThreshold, type Drawing, type ItemError, type PlanPage } from './helpers/pdfOracle'

/**
 * Embedded fonts in Save PDF… (docs/design/pdf-fonts.md work package F6).
 *
 * Render check: the app saves a PDF through the real dialog, `pdftoppm`
 * rasterizes each page at 150 dpi, and every string is compared with the
 * same string set in the same Noto file by Chromium under `direction: ltr`
 * (helpers/pdfOracle.ts has the method). The pass marks are the rows of
 * crates/pdfwrite/tests/fixtures/render/control.tsv, never a number here.
 *
 * Required when HEW_REQUIRE_PDF_ORACLE=1 (the web E2E job sets it, with
 * poppler installed); otherwise the render checks skip with a printed notice
 * when `pdftoppm` is missing. The skip is declared with the `preview-wall:`
 * annotation prefix only for the wall; this one is an environment skip and
 * is allowed to fail scripts/check-e2e-skips.mjs if it ever happens in CI,
 * which is the point of the variable.
 */

declare global {
  interface Window {
    __hew_test?: import('../src/test/harness').HewTestHarness
  }
}

test.skip(({ browserName }) => browserName !== 'chromium', 'the render oracle is Chromium; poppler is installed in the chromium job only')

const REQUIRED = oracleRequired()
const HAVE_POPPLER = havePdftoppm()
const SKIP_RENDER = !REQUIRED && !HAVE_POPPLER
if (SKIP_RENDER) console.log('pdf-fonts: SKIPPED the render checks: pdftoppm not found (set HEW_REQUIRE_PDF_ORACLE=1 to make this a failure)')

interface Lang {
  code: 'en' | 'ar' | 'ja'
}

/** Tiled 1:1 Top view on Letter with a cut-list page: trim captions, a page line, a cut list. */
const PRINT_PREFS = {
  paper: 'letter',
  lastMode: 'scaled',
  paperSeeded: true,
  cutList: true,
  scaled: { style: 'lineart', view: 'top', extent: 'model', scale: { paperMeters: 1, modelMeters: 1, label: '1:1', kind: 'preset' } },
}

async function boot(page: Page, lang: Lang['code'], parts: string[]): Promise<void> {
  await page.addInitScript(
    ({ lang, prefs }) => {
      localStorage.setItem('hew.settings.language', lang)
      localStorage.setItem('hew.settings.print', JSON.stringify(prefs))
    },
    { lang, prefs: PRINT_PREFS },
  )
  await page.goto('/')
  await page.waitForFunction(() => window.__hew_test?.isReady() === true, null, { timeout: 15_000 })
  await page.evaluate(() => window.__hew_test!.print.arm())
  await page.evaluate((names) => {
    const h = window.__hew_test!
    // One long slab (it tiles at 1:1 on Letter) and one small part per name.
    const slab = h.drawBox([0, 0, 0], [0.5, 0.3, 0], 0.02)
    h.setNodeName('object', slab, names[0])
    names.slice(1).forEach((n, i) => {
      const id = h.drawBox([0.6 + i * 0.1, 0, 0], [0.65 + i * 0.1, 0.05, 0], 0.02 + i * 0.01)
      h.setNodeName('object', id, n)
    })
  }, parts)
}

/** Ctrl+P, Save PDF…, wait for it; the labels are localized, the test ids are not. */
async function savePdf(page: Page): Promise<Uint8Array> {
  await page.keyboard.press('ControlOrMeta+p')
  const dialog = page.getByTestId('print-save-pdf')
  await expect(dialog).toBeVisible()
  await expect(dialog).toBeEnabled()
  await dialog.click()
  await expect(page.locator('[data-status=saved]')).toBeVisible({ timeout: 60_000 })
  const bytes = await page.evaluate(() => window.__hew_test!.print.lastPdfBytes())
  expect(bytes).not.toBeNull()
  return Uint8Array.from(bytes!)
}

interface Plan {
  pages: PlanPage[]
  faces: { face: string; bold: boolean }[]
  uncovered: { page: number; item: number; text: string }[]
  withFonts: boolean
}

async function planOf(page: Page): Promise<Plan> {
  const plan = await page.evaluate(() => window.__hew_test!.print.lastPdfPlan())
  expect(plan).not.toBeNull()
  return plan as unknown as Plan
}

const ARABIC = /[؀-ۿ]/
const LATIN = /[A-Za-z]/

interface Checked {
  errors: (ItemError & { page: number; rotate: number; sizeMm: number })[]
  masks: number
}

/** Compare every embedded-font and mask string of every page. */
async function renderCheck(pdf: Uint8Array, plan: Plan): Promise<Checked> {
  const browser = await launchReferenceBrowser()
  try {
    const out: Checked = { errors: [], masks: 0 }
    for (let pi = 0; pi < plan.pages.length; pi++) {
      const pg = plan.pages[pi]
      const uncovered = new Set(plan.uncovered.filter((u) => u.page === pi).map((u) => u.item))
      const drawing = (i: number): Drawing => {
        const it = pg.items[i] as { builtin?: boolean }
        if (it.builtin === true || !plan.withFonts) return uncovered.has(i) ? 'stack' : 'builtin'
        return uncovered.has(i) ? 'stack' : 'noto'
      }
      const { errors } = await compareStrings(browser, pg, rasterizePage(pdf, pi + 1), drawing)
      for (const e of errors) {
        const it = pg.items[e.index] as { rotate?: number; size_mm: number }
        out.errors.push({ ...e, page: pi, rotate: it.rotate ?? 0, sizeMm: it.size_mm })
        if (e.mode === 'stack') out.masks++
      }
    }
    return out
  } finally {
    await browser.close()
  }
}

function expectWithin(checked: Checked): void {
  const limit = threshold()
  const small = maskSmallThreshold()
  const limitOf = (e: Checked['errors'][number]): number => (e.mode === 'stack' && e.sizeMm < small.belowMm ? small.limit : limit)
  const bad = checked.errors.filter((e) => !(e.error <= limitOf(e)))
  const worst = checked.errors.reduce((m, e) => Math.max(m, e.error), 0)
  console.log(`pdf-fonts: ${checked.errors.length} strings compared, worst error ${worst.toFixed(3)} (threshold ${limit}; masks under ${small.belowMm} mm ${small.limit})`)
  for (const e of [...checked.errors].sort((a, b) => b.error - a.error).slice(0, 12)) console.log(`  ${e.error.toFixed(3)} p${e.page + 1} #${e.index} [${e.mode}] ${JSON.stringify(e.text)} crop ${e.crop.w}x${e.crop.h}`)
  expect(checked.errors.length).toBeGreaterThan(0)
  // A string that drew nothing in both renderings scores zero: every window holds ink in both.
  expect(checked.errors.filter((e) => e.inkPdf === 0 || e.inkRef === 0).map((e) => `page ${e.page + 1} item ${e.index} ${JSON.stringify(e.text)} ink pdf ${e.inkPdf} ref ${e.inkRef}`)).toEqual([])
  expect(bad.map((e) => `page ${e.page + 1} item ${e.index} ${JSON.stringify(e.text)} [${e.mode}] error ${e.error.toFixed(3)} over ${limitOf(e)}`)).toEqual([])
}

test.describe('PDF fonts render check', () => {
  test.skip(SKIP_RENDER, 'pdftoppm not found and HEW_REQUIRE_PDF_ORACLE is not 1')
  test.setTimeout(240_000)
  test('the oracle tools are present when HEW_REQUIRE_PDF_ORACLE=1', () => {
    expect(!REQUIRED || HAVE_POPPLER, 'HEW_REQUIRE_PDF_ORACLE=1 but pdftoppm (poppler-utils) is not installed').toBe(true)
  })

  test('Arabic UI: the cut list, a mixed Arabic and Latin line and the rotated trim caption match Noto under ltr', async ({ page }) => {
    await boot(page, 'ar', ['تحقق', 'تحقق Shed', 'Shed'])
    const pdf = await savePdf(page)
    const plan = await planOf(page)
    expect(plan.withFonts).toBe(true)
    expect(plan.faces.some((f) => f.face === 'arabic')).toBe(true)
    const texts = plan.pages.flatMap((p) => p.items.filter((i) => i.kind === 'text') as { text: string; rotate?: number }[])
    // The cases the design names are really on the pages.
    expect(texts.some((t) => ARABIC.test(t.text) && !LATIN.test(t.text) && t.rotate === undefined)).toBe(true) // cut list
    expect(texts.some((t) => ARABIC.test(t.text) && LATIN.test(t.text))).toBe(true) // mixed
    expect(texts.some((t) => ARABIC.test(t.text) && t.rotate === 90)).toBe(true) // rotated trim caption
    expectWithin(await renderCheck(pdf, plan))
  })

  test('English UI: Polish letters and the fraction ⅜ match Noto Sans', async ({ page }) => {
    await boot(page, 'en', ['Zażółć gęślą jaźń', '⅜ shelf', 'Größe'])
    const pdf = await savePdf(page)
    const plan = await planOf(page)
    expect(plan.withFonts).toBe(true)
    const texts = plan.pages.flatMap((p) => p.items.filter((i) => i.kind === 'text') as { text: string }[])
    expect(texts.some((t) => t.text.includes('Zażółć'))).toBe(true)
    expect(texts.some((t) => t.text.includes('⅜'))).toBe(true)
    expectWithin(await renderCheck(pdf, plan))
  })

  test('Japanese UI: the web has no Japanese font, so a Japanese part name is a mask, and matches the same string set in the preview stack', async ({ page }) => {
    await boot(page, 'ja', ['日本語', 'Shed'])
    const pdf = await savePdf(page)
    const plan = await planOf(page)
    expect(plan.faces.some((f) => f.face === 'japanese')).toBe(true)
    expect(plan.uncovered.some((u) => u.text.includes('日本語'))).toBe(true)
    const checked = await renderCheck(pdf, plan)
    expect(checked.errors.some((e) => e.mode === 'stack' && e.rotate === 0)).toBe(true)
    expectWithin(checked)
  })

  test('Mask items, rotated and not, from the writer\'s whole path, match the same string set in the preview stack', async ({ page }) => {
    // The dialog has no rotated string a locale leaves uncovered (the trim
    // caption is the only rotated one and every translated caption is
    // covered), so this hands the real font plan, canvas masks and wasm
    // writer a page with both.
    await boot(page, 'en', ['x'])
    const text = (x: number, y: number, s: string, rotate: number, bold: boolean, align: string) => ({ kind: 'text', x, y, size_mm: 4, bold, text: s, gray: 0, align, ...(rotate !== 0 ? { rotate } : {}) })
    const spec = {
      title: 'masks',
      pages: [
        {
          w_mm: 210,
          h_mm: 148,
          items: [
            text(20, 30, '日本語の部品名', 0, false, 'left'),
            text(105, 50, '图纸 Shed', 0, true, 'center'),
            text(190, 30, '日本語の部品名', 90, false, 'left'),
            text(150, 60, '日本語', 90, true, 'right'),
            text(20, 90, 'Zażółć', 0, false, 'left'),
          ],
        },
      ],
    }
    const bytes = await page.evaluate((s) => window.__hew_test!.print.buildPdfFromSpec(s as never), spec)
    const plan = await planOf(page)
    // The web asks for no installed font: all Han and kana stay uncovered.
    expect(plan.faces.some((f) => f.face === 'japanese')).toBe(true)
    expect(plan.uncovered.length).toBe(4)
    const checked = await renderCheck(Uint8Array.from(bytes), plan)
    const masks = checked.errors.filter((e) => e.mode === 'stack')
    expect(masks.some((e) => e.rotate === 0)).toBe(true)
    expect(masks.some((e) => e.rotate === 90)).toBe(true)
    expectWithin(checked)
  })
})

test.describe('PDF fonts offline', () => {
  test('with the four font files blocked, an Arabic save succeeds: Arabic strings are images, HEW and numbers are Helvetica', async ({ page }) => {
    const toasts: string[] = []
    page.on('console', (m) => {
      if (m.type() === 'error') toasts.push(m.text())
    })
    let blocked = 0
    await page.route(/NotoSans[^/]*\.ttf(\?.*)?$/, (route) => {
      blocked++
      return route.abort()
    })
    await boot(page, 'ar', ['تحقق'])
    const pdf = await savePdf(page)
    expect(blocked).toBeGreaterThan(0)
    const plan = await planOf(page)
    // No face loaded: the plan ran once, without fonts.
    expect(plan.withFonts).toBe(false)
    expect(plan.faces.length).toBeGreaterThan(0)
    const arabic = plan.uncovered.filter((u) => ARABIC.test(u.text))
    expect(arabic.length).toBeGreaterThan(0)
    const text = Buffer.from(pdf).toString('latin1')
    expect(text.startsWith('%PDF-')).toBe(true)
    // Masks: one image with an /SMask per Arabic string; no embedded font.
    expect((text.match(/\/SMask \d+ 0 R/g) ?? []).length).toBeGreaterThanOrEqual(arabic.length)
    expect(text).not.toContain('/Type0')
    expect(text).not.toContain('/FontFile2')
    expect(text).toContain('/BaseFont /Helvetica')
    // The "HEW" mark is still drawn, as text, in Helvetica.
    const items = plan.pages.flatMap((p) => p.items as { kind: string; text?: string; builtin?: boolean }[])
    expect(items.some((i) => i.kind === 'text' && i.text === 'HEW' && i.builtin === true)).toBe(true)
    // No error toast and nothing failed in the dialog.
    await expect(page.locator('[data-status=saved]')).toBeVisible()
    await expect(page.locator('[data-testid=toast]')).toHaveCount(0)
    expect(toasts.filter((m) => m.includes('[print]'))).toEqual([])
  })
})
