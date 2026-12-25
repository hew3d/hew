import { test, expect, type Page, type TestInfo } from '@playwright/test'
import { activateFromToolsMenu, clickWorld, expectStatus, setup, shot, volume } from './helpers/offset'
import { requiresPreview } from './helpers/preview'

// Drives a Preview feature: skipped in the production-shape run (e2e/helpers/preview.ts).
requiresPreview('shell')

/**
 * Shell, driven with real pointer and keyboard events: click a face to leave
 * it open, type a wall thickness, Enter. The volume read back through the
 * harness checks the kernel's answer (WP16: top open, 1 cm wall on a 1 m
 * cube leaves 1 − 0.98·0.98·0.99 of material).
 */

const CAMERA = { position: [3, -3, 3.2] as [number, number, number], target: [0.5, 0.5, 0.5] as [number, number, number] }

test('Shell: click the top face, type 1cm, Enter hollows the box and leaves the top open; undo restores it', async ({ page }) => {
  await setup(page, CAMERA)
  const box = await page.evaluate(() => window.__hew_test!.drawBox([0, 0, 0], [1, 1, 0], 1))
  expect(await volume(page, box)).toBeCloseTo(1, 6)

  await activateFromToolsMenu(page, 'Shell')
  await expectStatus(page, /Click a face to hollow out its object/)
  await clickWorld(page, [0.5, 0.5, 1])
  // A ghost is up at once, at a wall that suits the object.
  await expectStatus(page, /Type a wall thickness and press Enter/)
  await shot(page, 'shell-ghost')

  await page.keyboard.type('1cm')
  await page.keyboard.press('Enter')
  await page.waitForTimeout(150)
  expect(await volume(page, box)).toBeCloseTo(1 - 0.98 * 0.98 * 0.99, 6)
  await shot(page, 'shell-committed')

  await page.evaluate(() => window.__hew_test!.undo())
  await page.waitForTimeout(100)
  expect(await volume(page, box)).toBeCloseTo(1, 6)
})

test('Shell: a selected box with no face clicked becomes a closed hollow body', async ({ page }) => {
  await setup(page, CAMERA)
  const box = await page.evaluate(() => window.__hew_test!.drawBox([0, 0, 0], [1, 1, 0], 1))
  await page.evaluate((id) => window.__hew_test!.selectObjects([id]), box)
  await activateFromToolsMenu(page, 'Shell')
  await page.keyboard.type('1cm')
  await page.keyboard.press('Enter')
  await page.waitForTimeout(150)
  expect(await volume(page, box)).toBeCloseTo(1 - 0.98 ** 3, 6)
})

test('Shell: a negative thickness adds the wall outside; a wall too thick explains itself and changes nothing', async ({ page }) => {
  await setup(page, CAMERA)
  const box = await page.evaluate(() => window.__hew_test!.drawBox([0, 0, 0], [1, 1, 0], 1))
  await activateFromToolsMenu(page, 'Shell')
  await clickWorld(page, [0.5, 0.5, 1])

  // Too thick: the ghost goes, the status says why, Enter toasts it and leaves the box alone.
  await page.keyboard.type('60cm')
  await expectStatus(page, /wall leaves no room here/)
  await page.keyboard.press('Enter')
  await page.waitForTimeout(100)
  expect(await volume(page, box)).toBeCloseTo(1, 6)
  await shot(page, 'shell-too-thick')

  // Back to a sane value, outward this time: the original size stays as the inside.
  await page.keyboard.type('-1cm')
  await page.keyboard.press('Enter')
  await page.waitForTimeout(150)
  const bounds = await page.evaluate((id) => window.__hew_test!.getObjectBounds(id), box)
  expect(bounds[0]).toBeCloseTo(-0.01, 6)
  expect(bounds[3]).toBeCloseTo(1.01, 6)
})

test('Shell: entering from Move shows the same ghost as entering from Select', async ({ page }, testInfo) => {
  await setup(page, CAMERA)
  const box = await page.evaluate(() => window.__hew_test!.drawBox([0, 0, 0], [1, 1, 0], 1))
  await page.evaluate((id) => window.__hew_test!.selectObjects([id]), box)
  // The dock floats over the canvas. It is hidden for the shots, not masked:
  // a mask covers its box and leaves its blurred shadow, which the browser
  // does not paint bit for bit the same after repainting part of the dock.
  // The comparison is the ghost in the canvas, not the chrome.
  const canvasShot = async (): Promise<Buffer> => {
    await page.mouse.move(5, 5)
    await page.waitForTimeout(250)
    return page.locator('canvas').first().screenshot({
      style: '[data-testid="contextual-dock"] { visibility: hidden !important; }',
    })
  }

  await activateFromToolsMenu(page, 'Shell')
  const fromSelect = await canvasShot()

  // Back to Select, then through Move, whose cancel() clears the preview group.
  await page.keyboard.press('Escape')
  await page.keyboard.press(' ')
  await page.keyboard.press('m')
  await page.waitForTimeout(150)
  await activateFromToolsMenu(page, 'Shell')
  const fromMove = await canvasShot()
  if (!fromMove.equals(fromSelect)) await attachMismatch(page, testInfo, fromSelect, fromMove)
  expect(fromMove.equals(fromSelect)).toBe(true)

  // And the ghost is really there: typing a value would otherwise be the
  // first thing to draw it.
  await page.keyboard.press('Escape')
  await page.keyboard.press(' ')
  const bare = await canvasShot()
  expect(bare.equals(fromSelect)).toBe(false)
})

/** On a mismatch, keep what would settle it: both shots, where they differ,
 *  and what the page held over and in the canvas at the second shot. */
async function attachMismatch(page: Page, testInfo: TestInfo, a: Buffer, b: Buffer): Promise<void> {
  await testInfo.attach('from-select.png', { body: a, contentType: 'image/png' })
  await testInfo.attach('from-move.png', { body: b, contentType: 'image/png' })
  const report = await page.evaluate(async ([a64, b64]) => {
    const load = async (src: string): Promise<ImageData> => {
      const img = new Image()
      img.src = `data:image/png;base64,${src}`
      await img.decode()
      const c = document.createElement('canvas')
      c.width = img.width
      c.height = img.height
      const g = c.getContext('2d')!
      g.drawImage(img, 0, 0)
      return g.getImageData(0, 0, img.width, img.height)
    }
    const [da, db] = [await load(a64), await load(b64)]
    let count = 0
    let x0 = Infinity, y0 = Infinity, x1 = -1, y1 = -1
    if (da.width === db.width && da.height === db.height) {
      for (let i = 0; i < da.data.length; i += 4) {
        if (da.data[i] !== db.data[i] || da.data[i + 1] !== db.data[i + 1] || da.data[i + 2] !== db.data[i + 2]) {
          count++
          const p = i / 4, x = p % da.width, y = Math.floor(p / da.width)
          x0 = Math.min(x0, x); y0 = Math.min(y0, y); x1 = Math.max(x1, x); y1 = Math.max(y1, y)
        }
      }
    }
    const canvas = document.querySelector('canvas')!.getBoundingClientRect()
    const over: string[] = []
    for (const el of Array.from(document.body.querySelectorAll('*'))) {
      const r = el.getBoundingClientRect()
      const cs = getComputedStyle(el)
      if (r.width === 0 || r.height === 0 || cs.visibility === 'hidden' || cs.display === 'none') continue
      if (cs.position !== 'fixed' && cs.position !== 'absolute') continue
      if (r.right < canvas.left || r.left > canvas.right || r.bottom < canvas.top || r.top > canvas.bottom) continue
      over.push(`${el.tagName.toLowerCase()}.${String((el as HTMLElement).className).slice(0, 40)} [${r.left | 0},${r.top | 0} ${r.width | 0}x${r.height | 0}] opacity=${cs.opacity} "${(el.textContent ?? '').slice(0, 60)}"`)
    }
    const t = window.__hew_test!
    return {
      sizes: [da.width, da.height, db.width, db.height],
      diffPixels: count,
      diffBox: count > 0 ? [x0, y0, x1, y1] : null,
      hover: t.getHoverHighlight(),
      frames: t.frameCount(),
      status: document.body.innerText.split('\n').filter((l) => /Wall|Click a face/.test(l)),
      overCanvas: over,
    }
  }, [a.toString('base64'), b.toString('base64')])
  const text = JSON.stringify(report, (_k, v) => (typeof v === 'bigint' ? v.toString() : v), 2)
  // Body attachments ride inside the JSON report, which the local pipeline
  // keeps even when a retry passes; the log line survives any reporter.
  await testInfo.attach('mismatch.json', { body: text, contentType: 'application/json' })
  console.log(`shell ghost mismatch: ${text}`)
}
