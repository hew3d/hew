// @vitest-environment jsdom
/* oxlint-disable lingui/no-unlocalized-strings -- user-agent strings and test names. */
// The one table of which builds show the plugin-window warning. A plugin's
// window has a route to the internet that was measured closed in two places
// only (Firefox on the web, the Linux app whose webview has link preconnect
// off); any doubt shows the warning.

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { requiresPreview } from '../test/requiresPreview'
import { currentWindowWarning, windowWarning, type BuildFacts, type WindowWarning } from './windowWarning'

beforeEach((ctx) => requiresPreview(ctx, 'plugins'))

const UA = {
  chrome: 'Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/141.0 Safari/537.36',
  edge: 'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/141.0 Safari/537.36 Edg/141.0',
  firefox: 'Mozilla/5.0 (X11; Linux x86_64; rv:145.0) Gecko/20100101 Firefox/145.0',
  safari: 'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Safari/605.1.15',
  iosFirefox: 'Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) FxiOS/145.0 Mobile/15E148 Safari/605.1.15',
}

const web = (over: Partial<BuildFacts> = {}): BuildFacts => ({
  shop: false,
  tier: 'web',
  userAgent: '',
  brands: undefined,
  windowChrome: false,
  geckoFeature: false,
  linkPreconnectOff: false,
  ...over,
})

const table: [string, BuildFacts, WindowWarning][] = [
  ['Firefox on the web', web({ userAgent: UA.firefox, geckoFeature: true }), 'none'],
  ['Chrome', web({ userAgent: UA.chrome, brands: ['Not)A;Brand', 'Chromium', 'Google Chrome'], windowChrome: true }), 'firm'],
  ['Edge', web({ userAgent: UA.edge, brands: ['Chromium', 'Microsoft Edge'], windowChrome: true }), 'firm'],
  ['Brave', web({ userAgent: UA.chrome, brands: ['Chromium', 'Brave'] }), 'firm'],
  ['Chromium that reports no brands, by window.chrome', web({ userAgent: UA.chrome, windowChrome: true }), 'firm'],
  ['Safari', web({ userAgent: UA.safari }), 'soft'],
  ['Firefox on an iPhone', web({ userAgent: UA.iosFirefox }), 'soft'],
  ['an unidentified engine', web(), 'soft'],
  ['a user agent that says Firefox without the Gecko feature', web({ userAgent: UA.firefox }), 'soft'],
  ['the Gecko feature without a Firefox user agent', web({ userAgent: UA.safari, geckoFeature: true }), 'soft'],
  ['Chrome claiming to be Firefox', web({ userAgent: UA.firefox, brands: ['Chromium'], windowChrome: true }), 'firm'],
  ['the Linux app with link preconnect off', web({ tier: 'linux-desktop', userAgent: UA.safari, linkPreconnectOff: true }), 'none'],
  ['the Linux app with link preconnect on, or not yet known', web({ tier: 'linux-desktop', userAgent: UA.safari }), 'soft'],
  ['Shop Mode on a Linux tier', web({ shop: true, tier: 'linux-desktop' }), 'none'],
  ['the Mac app', web({ tier: 'macos-desktop', userAgent: UA.safari }), 'soft'],
  ['the Windows app, though its engine is Chromium', web({ tier: 'windows-desktop', userAgent: UA.edge, brands: ['Chromium'], windowChrome: true }), 'soft'],
  ['Shop Mode in Chrome', web({ shop: true, userAgent: UA.chrome, brands: ['Chromium'], windowChrome: true }), 'none'],
  ['Shop Mode in Safari', web({ shop: true, userAgent: UA.safari }), 'none'],
  ['Shop Mode in an unidentified engine', web({ shop: true }), 'none'],
]

describe('windowWarning', () => {
  it.each(table)('%s', (_name, facts, expected) => {
    expect(windowWarning(facts)).toBe(expected)
  })
})

describe('currentWindowWarning reads the running browser each time', () => {
  const stub = (userAgent: string, brands?: string[]) => {
    vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue(userAgent)
    if (brands !== undefined) {
      Object.defineProperty(navigator, 'userAgentData', { configurable: true, value: { brands: brands.map((brand) => ({ brand, version: '1' })) } })
    }
  }
  afterEach(() => {
    vi.restoreAllMocks()
    vi.unstubAllGlobals()
    delete (navigator as { userAgentData?: unknown }).userAgentData
  })

  it('is firm in Chrome, by its brands', () => {
    stub(UA.chrome, ['Chromium', 'Google Chrome'])
    expect(currentWindowWarning()).toBe('firm')
  })

  it('is firm in Chrome, by window.chrome alone', () => {
    stub(UA.chrome)
    vi.stubGlobal('chrome', {})
    expect(currentWindowWarning()).toBe('firm')
  })

  it('is soft in Safari', () => {
    stub(UA.safari)
    expect(currentWindowWarning()).toBe('soft')
  })

  // jsdom is not Gecko, so the second sign is absent here.
  it('is not lifted by a Firefox user agent alone', () => {
    stub(UA.firefox)
    expect(currentWindowWarning()).toBe('soft')
  })
})
