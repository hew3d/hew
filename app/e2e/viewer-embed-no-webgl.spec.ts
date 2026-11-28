import { test, expect } from '@playwright/test'
import { EMBED_STRINGS } from '../src/viewer/embedStrings'
import { startEmbedServer, type EmbedServer } from './helpers/embedServer'

/**
 * The `<hew-viewer>` embed with WebGL switched off in the browser's launch flags
 * (docs/design/model-viewer.md section 8, W12, the WebGL line). Its own file: the flags
 * are a launch option, and a launch option cannot change inside a describe block.
 */

test.skip(({ browserName }) => browserName !== 'chromium', 'the viewer checks read pixels as SwiftShader draws them, and a launch flag is Chromium-only')

test.use({ launchOptions: { args: ['--disable-webgl', '--disable-webgl2'] } })

let embed: EmbedServer | undefined

/** The server the suite started; a test that runs without it is a broken suite. */
function server(): EmbedServer {
  if (embed === undefined) throw new Error('the test server did not start')
  return embed
}

test.beforeAll(async () => {
  embed = await startEmbedServer()
})

test.afterAll(async () => {
  await embed?.close()
})

test('with WebGL off in the browser, the "3D isn\'t available" message shows', async ({ page }) => {
  server().setMarkup('<hew-viewer src="/models/parts.hew" style="width:640px"></hew-viewer>')
  await page.goto(`${server().origin}/page.html`)
  const hasWebgl = await page.evaluate(() => document.createElement('canvas').getContext('webgl2') !== null)
  expect(hasWebgl).toBe(false)
  await page.locator('hew-viewer button.hewe-start').click()
  const root = page.locator('hew-viewer [data-hew-viewer-root]')
  await expect(root).toHaveAttribute('data-state', 'error', { timeout: 20_000 })
  await expect(root).toHaveAttribute('data-error', 'webgl')
  await expect(root.getByRole('alert')).toHaveText(EMBED_STRINGS.en.errorWebgl)
})
