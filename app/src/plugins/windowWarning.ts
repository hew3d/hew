/**
 * Which builds warn that a plugin's window may be able to send what the
 * plugin reads to the internet. This is the only place the table lives. The
 * shell's native confirmations have their own rule, by its target platform.
 *
 * The route was measured closed in Firefox on the web and in the Linux app
 * where the shell turned WebKitGTK's link preconnect off. Shop Mode opens no
 * windows. Everything else warns, so a wrong guess about
 * the engine shows the warning rather than hiding it: `firm` where the
 * route was measured open (Chromium on the web), `soft` where it is
 * unmeasured or unknown.
 */

import { isMac, isWindows } from '../platform'
import { isTauri } from '../io/fileHost'
import { linuxPreconnectOff, windowTier, type WindowTier } from './windowsGate'

export type WindowWarning = 'none' | 'soft' | 'firm'

export interface BuildFacts {
  shop: boolean
  tier: WindowTier
  userAgent: string
  /** `navigator.userAgentData` brand names. */
  brands: readonly string[] | undefined
  windowChrome: boolean
  /** `mozInnerScreenX` on `window`, which only Gecko has. */
  geckoFeature: boolean
  /** The Linux app's shell said link preconnect is off in this webview. */
  linkPreconnectOff: boolean
}

export function windowWarning(facts: BuildFacts): WindowWarning {
  if (facts.shop) return 'none'
  if (facts.tier === 'linux-desktop') return facts.linkPreconnectOff ? 'none' : 'soft'
  if (facts.tier !== 'web') return 'soft'
  // A Chromium sign outweighs a user agent that claims to be Firefox.
  if (facts.windowChrome || facts.brands?.includes('Chromium') === true) return 'firm'
  if (facts.userAgent.includes('Firefox/') && facts.geckoFeature) return 'none'
  return 'soft'
}

/** The table's answer for the running build, read at each call. */
export function currentWindowWarning(shop = false): WindowWarning {
  const nav = navigator as Navigator & { userAgentData?: { brands?: readonly { brand: string }[] } }
  return windowWarning({
    shop,
    tier: windowTier(isTauri ? 'desktop' : 'web', { isMac, isWindows }),
    userAgent: nav.userAgent,
    brands: nav.userAgentData?.brands?.map((b) => b.brand),
    windowChrome: (window as { chrome?: unknown }).chrome !== undefined,
    geckoFeature: 'mozInnerScreenX' in window,
    linkPreconnectOff: linuxPreconnectOff(),
  })
}
