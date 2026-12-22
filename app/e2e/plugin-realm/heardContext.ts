/**
 * A browser context whose connections can be heard. Playwright's ordinary
 * contexts are off-the-record, and its default Chromium is the headless
 * shell: in either, Chromium never acts on a `<link rel=preconnect>`, so a
 * listener hears nothing whether or not anything stops it. A persistent
 * profile in the full Chromium does connect. Playwright's Firefox makes no
 * speculative connection, and Firefox gathers no ICE candidate on loopback,
 * unless the preferences below say so.
 */
import { chromium, firefox, webkit, type BrowserContext, type TestInfo } from '@playwright/test'

const FIREFOX_PREFS = {
  'network.http.speculative-parallel-limit': 6,
  'network.preconnect': true,
  'network.predictor.enabled': true,
  'network.prefetch-next': true,
  'network.dns.disablePrefetch': false,
  'media.peerconnection.ice.loopback': true,
  'media.peerconnection.ice.obfuscate_host_addresses': false,
}

export async function heardContext(info: TestInfo): Promise<BrowserContext> {
  const name = info.project.use.defaultBrowserType ?? info.project.use.browserName ?? 'chromium'
  const engine = { chromium, firefox, webkit }[name]
  const { baseURL, viewport, launchOptions, userAgent } = info.project.use
  const context = await engine.launchPersistentContext(info.outputPath('profile'), {
    ...launchOptions,
    ...(name === 'chromium' ? { channel: 'chromium' } : {}),
    ...(name === 'firefox' ? { firefoxUserPrefs: FIREFOX_PREFS } : {}),
    baseURL,
    viewport,
    userAgent,
    serviceWorkers: 'block',
  })
  // What playwright.config.ts seeds in an ordinary context's storage.
  await context.addInitScript(() => {
    try {
      localStorage.setItem('hew.settings.showWelcome', 'false')
      localStorage.setItem('hew.debug.gpuProfile', 'hardware')
    } catch {
      /* an opaque-origin frame has no storage */
    }
  })
  return context
}
