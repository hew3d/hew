/* oxlint-disable lingui/no-unlocalized-strings -- the refusal explanations here are the English detail a plugin's code reads; a person sees the errorCopy.ts wording for host_capability_missing (D35, D36). */
/**
 * Where plugin windows may open (CB-RULINGS R43, R45, R50). One committed
 * constant per tier: the web build (any browser), and the Linux, macOS and
 * Windows desktop. A tier whose constant is `false` refuses `hew.ui.open`
 * with `host_capability_missing` and hides `ui.open:` actions, as Shop Mode
 * does, because a window's boundary has not been shown to hold there:
 *
 *  - Linux desktop: on (R50). `inert` on a window's frame does not stop
 *    its page's own `focus()` in WebKitGTK (R48), but no key meant for Hew
 *    reaches a page there. Recorded residual: while a hostile page keeps
 *    trying, a few keys typed into a Hew field are lost, until the third
 *    focus it takes from the person's typing stops the plugin.
 *  - web: on (R50). `inert` does not stop a framed page's `focus()` in
 *    Chromium either; the boot script's focus gate does, and a page that
 *    takes the focus by another route is stopped. Recorded residual: a
 *    hostile plugin window can receive at most 3 keystrokes meant for a Hew
 *    text field before Hew stops the plugin.
 *  - macOS desktop: on. The macOS run of the surface-bridge rows, the
 *    hostile fixtures and the typing protection passed on WKWebView, which
 *    ignores the `webrtc` policy rule as Chromium does, so the boot lock is
 *    the barrier there too.
 *  - Windows desktop: on, for the preview (R43, R52). The surface-bridge
 *    and hostile rows passed in WebView2 on a virtual machine; a gray
 *    rectangle was drawn over part of the model while a window was open
 *    there, and no real PC has been tried. Plugin windows must be checked on
 *    a real Windows PC before the feature leaves Preview.
 *
 * On the Linux desktop a second condition holds windows shut whatever the
 * constant says (R45, R49): the shell must report that WebKitGTK's link
 * preconnect is off in this webview (`plugin_link_preconnect_off`). Until
 * it says so, or where it cannot (a WebKitGTK older than 2.42), plugin
 * windows are refused on that run.
 *
 * A change to the boot script, the all-frames guard or the frame policy
 * does not turn a tier off. The rows it affects are added to the untested
 * record in docs/agents/PLUGINS.md, which names the run that would show
 * them. Only a host told its tier reads these.
 */

import { logRefusal, PluginError } from './pluginError'

/** A place Hew runs plugin windows in. Shop Mode refuses them all and is
 *  not a tier. */
export type WindowTier = 'web' | 'linux-desktop' | 'macos-desktop' | 'windows-desktop'

/** The web build, in any browser. */
export const PLUGIN_WINDOWS_ON_WEB: boolean = true
/** The Linux desktop (WebKitGTK). */
export const PLUGIN_WINDOWS_ON_LINUX_DESKTOP: boolean = true
/** The macOS desktop (WKWebView). */
export const PLUGIN_WINDOWS_ON_MACOS_DESKTOP: boolean = true
/** The Windows desktop (WebView2). On for the preview; see the note above. */
export const PLUGIN_WINDOWS_ON_WINDOWS_DESKTOP: boolean = true

/** Each tier's constant. */
export const PLUGIN_WINDOWS: Readonly<Record<WindowTier, boolean>> = {
  web: PLUGIN_WINDOWS_ON_WEB,
  'linux-desktop': PLUGIN_WINDOWS_ON_LINUX_DESKTOP,
  'macos-desktop': PLUGIN_WINDOWS_ON_MACOS_DESKTOP,
  'windows-desktop': PLUGIN_WINDOWS_ON_WINDOWS_DESKTOP,
}

/** What a plugin is told when it asks for a window on a tier that is off. */
export const WINDOWS_REFUSAL: Readonly<Record<WindowTier, string>> = {
  web: 'Plugin windows are not available in the browser yet.',
  'linux-desktop': 'Plugin windows are not available on Linux yet.',
  'macos-desktop': 'Plugin windows are not available on macOS yet.',
  'windows-desktop': 'Plugin windows are not available on Windows yet.',
}

/** The Windows desktop's words, as R43 set them. */
export const WINDOWS_DESKTOP_REFUSAL = WINDOWS_REFUSAL['windows-desktop']

/** The tier a host is on: web or desktop, and the desktop's system. */
export function windowTier(platform: 'web' | 'desktop', os: { isMac: boolean; isWindows: boolean }): WindowTier {
  if (platform === 'web') return 'web'
  if (os.isWindows) return 'windows-desktop'
  if (os.isMac) return 'macos-desktop'
  return 'linux-desktop'
}

/** Turned on for the session by the test-hook build's harness call, for the
 *  gate runs themselves; an ordinary build has no way to set it. */
let allowedForSession = false
const listeners = new Set<() => void>()

/** Whether plugin windows may open on `tier` now. */
export function pluginWindowsOn(tier: WindowTier, constant: boolean = PLUGIN_WINDOWS[tier]): boolean {
  return constant || allowedForSession
}

/** Whether the Windows desktop may open plugin windows now. */
export function pluginWindowsOnWindows(constant: boolean = PLUGIN_WINDOWS_ON_WINDOWS_DESKTOP): boolean {
  return pluginWindowsOn('windows-desktop', constant)
}

/** What a plugin is told on a Linux desktop whose webview could not turn
 *  link preconnect off. */
export const LINUX_PRECONNECT_REFUSAL =
  'Plugin windows are not available on this system: its WebKitGTK cannot turn off link preconnect (WebKitGTK 2.42 or newer is needed).'

/** The same refusal under its name in the ledger, for the log. A plugin is
 *  still answered `host_capability_missing`. */
const PRECONNECT_STAYS_OPEN = new PluginError('linux_link_preconnect', LINUX_PRECONNECT_REFUSAL)

/** R45 on the Linux desktop: whether the shell turned WebKitGTK's link
 *  preconnect off in this webview. Unknown until it answers. */
let linuxPreconnect: 'unknown' | 'off' | 'open' = 'unknown'

/** Whether `tier`'s engine closes what a window's page could otherwise
 *  reach on its own: only the Linux desktop has a condition, and only the
 *  shell's plain yes meets it. */
export function engineBarrierHeld(tier: WindowTier): boolean {
  return tier !== 'linux-desktop' || linuxPreconnect === 'off'
}

/** Asks the shell whether link preconnect is off in this webview; any
 *  answer but `true`, or no answer, keeps the Linux desktop's windows
 *  shut for this run. */
export async function checkLinuxPreconnect(invoke: (command: string) => Promise<unknown>): Promise<void> {
  let off = false
  try {
    off = (await invoke('plugin_link_preconnect_off')) === true
  } catch {
    off = false
  }
  linuxPreconnect = off ? 'off' : 'open'
  if (!off) logRefusal(PRECONNECT_STAYS_OPEN)
  for (const fn of listeners) fn()
}

/** A host's gate for `tier`: the tier's constant (or the session's
 *  override) and its engine's condition, with what a plugin is told. */
export function windowGateFor(tier: WindowTier): { pluginWindows(): boolean; readonly refusal: string } {
  return {
    pluginWindows: () => pluginWindowsOn(tier) && engineBarrierHeld(tier),
    get refusal(): string {
      return pluginWindowsOn(tier) && !engineBarrierHeld(tier) ? LINUX_PRECONNECT_REFUSAL : WINDOWS_REFUSAL[tier]
    },
  }
}

/** The harness call (`__hew_test.plugins.allowPluginWindows`, also under
 *  its first name `allowWindowsOnWindows`), present only in a test-hook
 *  build: every tier's refusal is off for the session. */
export function allowPluginWindowsForSession(): void {
  if (allowedForSession) return
  allowedForSession = true
  for (const fn of listeners) fn()
}

/** Calls `fn` when the answer of `pluginWindowsOn` may have changed. */
export function onPluginWindowsGate(fn: () => void): () => void {
  listeners.add(fn)
  return () => listeners.delete(fn)
}

/** For specs: the session's override back off, and the Linux desktop's
 *  engine condition unknown again. */
export function resetPluginWindowsGate(): void {
  allowedForSession = false
  linuxPreconnect = 'unknown'
}
