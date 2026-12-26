/**
 * `test` for specs that keep files in the browser (the library, plugins).
 *
 * Playwright's WebKit contexts are private windows: nothing in them has a
 * profile directory, and there the origin-private file system refuses every
 * call. A person's browser has one, so on WebKit these specs run in a
 * context with a temporary profile of its own. Other engines keep the
 * default context. What a private window does is private-window.spec.ts.
 */
import { test as base, type BrowserContext, type BrowserContextOptions } from '@playwright/test'

export * from '@playwright/test'

export const test = base.extend<{ profileContext: (options: BrowserContextOptions) => Promise<BrowserContext> }>({
  // A second window for a test that needs one: like `context`, it has a
  // profile on WebKit.
  profileContext: async ({ browser, browserName, playwright, launchOptions, headless, storageState }, use) => {
    const opened: BrowserContext[] = []
    await use(async (options) => {
      let context: BrowserContext
      if (browserName === 'webkit') {
        // An empty path is a fresh temporary profile, removed on close. The
        // runner applies the project's context options here too, except the
        // stored state, which a profile takes afterwards.
        context = await playwright.webkit.launchPersistentContext('', { ...launchOptions, ...options, headless })
        if (typeof storageState === 'object') await context.setStorageState(storageState)
      } else {
        context = await browser.newContext(options)
      }
      opened.push(context)
      return context
    })
    for (const context of opened) await context.close()
  },
  context: async ({ profileContext }, use) => {
    await use(await profileContext({}))
  },
  page: async ({ context }, use) => {
    // A profile opens with a window already.
    await use(context.pages()[0] ?? (await context.newPage()))
  },
})

/** `test.use` options for a test that reads and writes the clipboard. WebKit
 *  has no write permission to grant: the read grant covers both there. */
export const CLIPBOARD_ACCESS = {
  permissions: async ({ browserName }: { browserName: string }, use: (permissions: string[]) => Promise<void>) =>
    use(browserName === 'webkit' ? ['clipboard-read'] : ['clipboard-read', 'clipboard-write']),
}
