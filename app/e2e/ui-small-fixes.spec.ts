import { test, expect, type Page } from '@playwright/test'

declare global {
  interface Window {
    __hew_test?: import('../src/test/harness').HewTestHarness
  }
}

/**
 * Two small pieces of the shell, driven with real clicks and keys: Edit ▸
 * Select None while the Outliner filter has focus, and the status bar staying
 * on one line through a latched flight.
 */

async function setup(page: Page): Promise<void> {
  await page.goto('/')
  await page.waitForFunction(() => window.__hew_test?.isReady() === true, null, {
    timeout: 120_000,
  })
}

/** Draw a box and select it with a real click on its Outliner row. */
async function selectABox(page: Page): Promise<string> {
  const id = await page.evaluate(() => window.__hew_test!.drawBox([0, 0, 0], [1, 1, 0], 1))
  await page.getByRole('complementary', { name: 'Tray' }).getByText('Object 1', { exact: true }).last().click()
  await expect.poll(() => page.evaluate(() => window.__hew_test!.getSelection().length)).toBe(1)
  return id
}

test('Edit ▸ Select None clears the selection while the Outliner filter has focus', async ({ page }) => {
  await setup(page)
  await selectABox(page)
  const filter = page.getByRole('textbox', { name: 'Filter outliner' })
  await filter.click()
  await filter.pressSequentially('Obj')
  await expect(filter).toBeFocused()
  expect(await page.evaluate(() => window.__hew_test!.getSelection().length)).toBe(1)

  await page.getByTestId('menu-bar').getByRole('button', { name: 'Edit' }).click()
  await page.getByText('Select None', { exact: true }).click()

  await expect.poll(() => page.evaluate(() => window.__hew_test!.getSelection().length)).toBe(0)
  // The filter keeps what was typed.
  await expect(filter).toHaveValue('Obj')
})

for (const width of [1440, 1100, 800]) {
  test(`a latched flight keeps the status bar on one line at ${width}px`, async ({ page }) => {
    await page.setViewportSize({ width, height: 800 })
    await setup(page)
    // Deny the Pointer Lock API, as camera-fly.spec.ts does: headless
    // browsers differ on it, and a lock taken away would end the flight.
    await page.evaluate(() => {
      document.querySelector('canvas')!.requestPointerLock = function () {
        setTimeout(() => document.dispatchEvent(new Event('pointerlockerror')), 0)
        return Promise.resolve()
      }
    })
    await page.getByRole('button', { name: 'Camera' }).click()
    await page.getByText('Fly', { exact: true }).click()
    const label = page.getByTestId('fly-hint')
    await expect(label).toBeVisible()
    const legend = page.getByText(/Esc exits/)
    await expect(legend).toBeVisible()
    await page.screenshot({ path: `test-results/fly-status-${width}.png` })

    const oneLine = (await label.boundingBox())!.height
    expect((await legend.boundingBox())!.height).toBeLessThan(oneLine * 1.5)
    // The tool's name beside it stays on one line too.
    const tool = label.locator('xpath=preceding-sibling::span[2]')
    expect((await tool.boundingBox())!.height).toBeLessThan(oneLine * 1.5)
    // The whole legend is still readable on hover when it is cut short, and
    // in a wide window it is not cut at all: the tool's hint gives way first.
    await expect(legend).toHaveAttribute('title', /Esc exits/)
    if (width >= 1440) {
      expect(await legend.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(0)
    }
  })
}
