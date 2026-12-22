/**
 * Widening a plugin's optional permissions, asked of the person.
 *
 * `requestGrant` is the one path both askers take: a person turning a switch
 * on in Settings > Plugins, and (on the web) a running plugin that asked for
 * more through `hew.permissions.request`. On the desktop the shell asks in
 * its own native confirmation (`plugin_set_grant`); on the web this shows the
 * consent sheet in its grant mode, with the lines the kernel wrote
 * (`plugin_grant_lines`; no permission text is composed here), and writes the
 * grant only after "Allow". Cancel has focus, Enter accepts nothing and
 * Escape cancels. The answer is read from the record as stored afterwards,
 * never assumed: a "no" leaves it as it was.
 *
 * The sheet is mounted on its own, so it shows over a document window as well
 * as over Settings. Only one is open at a time in a window.
 */

import { createElement } from 'react'
import { createRoot } from 'react-dom/client'
import { ConsentSheet } from './ConsentSheet'
import type { PluginLang } from './contributionView'
import { grantCapable, pluginInstaller } from './installer'
import { PluginError } from './pluginError'
import { displayName } from './pluginText'
import type { GrantDecider } from './storeAccess'
import type { ConsentPayload, PermissionLine, PluginInstaller } from './types'
import { recordFingerprint } from './webPluginStore'

export type GrantOutcome = 'granted' | 'declined'

let sheetOpen = false

/** Shows the grant sheet; resolves `true` on "Allow", `false` on a cancel.
 *  An abort of `signal` takes the sheet off the page and resolves `false`. */
function askOnSheet(consent: ConsentPayload, grant: { added: PermissionLine[]; warnings: string[] }, signal?: AbortSignal): Promise<boolean> {
  return new Promise((resolve) => {
    if (signal?.aborted === true) return resolve(false)
    const box = document.createElement('div')
    document.body.appendChild(box)
    const root = createRoot(box)
    let done = false
    const finish = (answer: boolean): void => {
      if (done) return
      done = true
      signal?.removeEventListener('abort', withdraw)
      sheetOpen = false
      root.unmount()
      box.remove()
      resolve(answer)
    }
    const withdraw = (): void => finish(false)
    signal?.addEventListener('abort', withdraw, { once: true })
    sheetOpen = true
    root.render(createElement(ConsentSheet, { consent, grant, onInstall: () => finish(true), onCancel: () => finish(false) }))
  })
}

/**
 * Asks whether plugin `id` may also have the optional permissions `add` and
 * writes the wider grant when the person says yes. Rejects (a `PluginError`)
 * when the plugin is not installed or does not declare one of the names,
 * when another question is open, or where there is nobody to ask. A record
 * that changed while the person was deciding is asked about again. Once `signal` aborts (a
 * plugin's question that timed out or whose plugin went), the sheet leaves
 * the page, nothing is written and the answer is `declined`. The desktop
 * branch is the Settings switch's and takes no signal. `lang` is the
 * plugin's language, which names it on the sheet.
 */
export async function requestGrant(inst: PluginInstaller, id: string, add: string[], signal?: AbortSignal, lang?: PluginLang): Promise<GrantOutcome> {
  const cap = grantCapable(inst)
  // oxlint-disable-next-line lingui/no-unlocalized-strings -- host refusal: the page shows its English explanation as written (D35)
  if (cap === null) throw new PluginError('unsupported', 'Permissions cannot be changed here.', { what: 'change' })
  const row = (await inst.list()).find((l) => l.kind === 'installed' && l.installed.id === id)
  // oxlint-disable-next-line lingui/no-unlocalized-strings -- host refusal: the page shows its English explanation as written (D35)
  if (row === undefined || row.kind !== 'installed') throw new PluginError('not_installed', 'The plugin is not installed.', { id })
  const declared = row.manifest.optionalPermissions ?? []
  if (add.some((n) => !declared.includes(n))) {
    // oxlint-disable-next-line lingui/no-unlocalized-strings -- host refusal: the page shows its English explanation as written (D35)
    throw new PluginError('unknown_permission', 'This plugin does not declare one of the permissions asked for.')
  }
  const holdsAll = (granted: readonly string[], names: string[] = add): boolean => names.every((n) => granted.includes(n))
  if (holdsAll(row.installed.optional_granted)) return 'granted'
  const cancelled = (): boolean => signal?.aborted === true
  if (cancelled()) return 'declined'

  if (inst.tier === 'desktop') {
    // The shell asks, and answers with the record as it stands.
    const optional = [...new Set([...row.installed.optional_granted, ...add])]
    return holdsAll((await cap.setGrant(id, [...row.installed.grant], optional)).optional_granted) ? 'granted' : 'declined'
  }

  // oxlint-disable-next-line lingui/no-unlocalized-strings -- host refusal: the page shows its English explanation as written (D35)
  if (sheetOpen) throw new PluginError('confirmation_open', 'Another confirmation is already open. Answer it first, then try again.')
  // oxlint-disable-next-line lingui/no-unlocalized-strings -- host refusal: the page shows its English explanation as written (D35)
  if (cap.grantLines === undefined) throw new PluginError('unsupported', 'This build of Hew cannot say what a permission would allow.', { what: 'permission' })
  let shown = row
  let want = add
  // What was shown is what is written: a plugin that changed while the person
  // decided is asked about again, as it is now.
  for (;;) {
    const grant = [...shown.installed.grant]
    const optional = [...new Set([...shown.installed.optional_granted, ...want])]
    const lines = await cap.grantLines(id, grant, optional)
    const consent: ConsentPayload = {
      id,
      name: displayName(shown.manifest, lang),
      version: shown.installed.version,
      permissions: [],
      optional: [],
      warnings: [],
      on_startup: false,
      shows_windows: false,
      activation_reason: null,
      signer: null,
      unsigned: false,
      source: shown.installed.source,
      replaces: null,
      update: null,
    }
    // oxlint-disable-next-line lingui/no-unlocalized-strings -- host refusal: the page shows its English explanation as written (D35)
    if (sheetOpen) throw new PluginError('confirmation_open', 'Another confirmation is already open. Answer it first, then try again.')
    if (cancelled()) return 'declined'
    if (!(await askOnSheet(consent, lines, signal))) return 'declined'
    const now = (await inst.list()).find((l) => l.kind === 'installed' && l.installed.id === id)
    if (cancelled()) return 'declined'
    // oxlint-disable-next-line lingui/no-unlocalized-strings -- host refusal: the page shows its English explanation as written (D35)
    if (now === undefined || now.kind !== 'installed') throw new PluginError('not_installed', 'The plugin is not installed.', { id })
    if (recordFingerprint(now.installed) === recordFingerprint(shown.installed)) {
      return holdsAll((await cap.setGrant(id, grant, optional)).optional_granted, want) ? 'granted' : 'declined'
    }
    // Names it no longer declares are dropped from the request.
    want = want.filter((n) => (now.manifest.optionalPermissions ?? []).includes(n))
    if (want.length === 0) return 'declined'
    if (holdsAll(now.installed.optional_granted, want)) return 'granted'
    shown = now
  }
}

/** The web's answer to a running plugin that asks for more
 *  (`hew.permissions.request`): the sheet, over the document window. */
export function decideGrant(id: string, add: string[], signal?: AbortSignal): Promise<GrantOutcome> {
  return requestGrant(pluginInstaller(), id, add, signal)
}

/** `decideGrant` as the host's `GrantDecider`. */
export const webGrantDecider: GrantDecider = { decide: decideGrant }
