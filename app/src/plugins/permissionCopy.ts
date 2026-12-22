/**
 * What consent shows in Hew's own words, from the codes Rust reports
 * (`ConsentCode` in `crates/plugin-host/src/consent.rs`) and, for a
 * permission, its manifest name. The only wording on the page: a coverage
 * test reads the Rust sources and fails when a code has no message here.
 */

import { i18n } from '@lingui/core'
import { msg } from '@lingui/core/macro'
import type { MessageDescriptor } from '@lingui/core'
import { cleanText, MAX_NAME_CHARS } from './pluginText'

const FIXED: Record<string, MessageDescriptor> = {
  'model.read': msg`Read the model: every object, component, material, tag, and attribute`,
  'model.write': msg`Change the model: draw, move, delete, and edit geometry`,
  'attributes.write': msg`Store its own data on parts, materials, and the document`,
  view: msg`Change the selection, hide and show parts, and move the camera`,
  'documents.save': msg`Save, export, and import files`,
  'documents.discard': msg`Close or revert documents`,
  'documents.other': msg`Act on every open document, not only the current one`,
  files: msg`Ask you to pick files, and save files you choose`,
  clipboard: msg`Read and write the clipboard`,
  library: msg`Add to and change your Library`,
}

/** The line for a permission named as the manifest writes it
 *  (`model.read`, `attributes.write:com.x`). A name with no message here
 *  falls back to the text the payload carried. */
export function permissionText(name: string, fallback?: string): string {
  const fixed = Object.prototype.hasOwnProperty.call(FIXED, name) ? FIXED[name] : undefined
  if (fixed !== undefined) return i18n._(fixed)
  if (name.startsWith('attributes.write:')) {
    const namespace = cleanText(name.slice('attributes.write:'.length), 200)
    return i18n._(msg`Store data under the "${namespace}" namespace`)
  }
  return fallback !== undefined ? cleanText(fallback, 200) : cleanText(name, 200)
}

/** The English source of two lines, for specs. */
// oxlint-disable-next-line lingui/no-unlocalized-strings -- the source text a spec compares with
export const UNSIGNED_LINE = 'Unsigned. Hew cannot tell who made this.'
// oxlint-disable-next-line lingui/no-unlocalized-strings -- the source text a spec compares with
export const REVIEW_LINE = "This plugin's folder now asks for different permissions."

type Args = Record<string, string | undefined>

/** One of Hew's consent lines. A plugin-written value is cleaned and, for a
 *  clash, stands on a line of its own after a fixed label line, so it cannot
 *  pass for Hew's words. A code this build does not know says the
 *  permissions line, as the native dialog does. */
export function consentLine(code: string, args: Args = {}): string {
  const value = (key: string, max = MAX_NAME_CHARS): string => cleanText(args[key] ?? '', max)
  switch (code) {
    case 'unsigned':
      return i18n._(msg`Unsigned. Hew cannot tell who made this.`)
    case 'shows_windows':
      return i18n._(msg`Shows its own windows and panels`)
    case 'listed_at':
      return i18n._(msg`From the Hew plugin list. Published at:`)
    case 'folder_can_change':
      return i18n._(msg`The files in this folder can change after you install.`)
    case 'folder_kept':
      return i18n._(msg`Your folder and its files are left as they are.`)
    case 'replaces': {
      const name = value('name')
      const version = value('version')
      return i18n._(msg`Replaces:
${name} v${version}
Hew cannot check it is the same author.`)
    }
    case 'reinstall': {
      const version = value('version')
      return i18n._(msg`Replaces the installed copy of v${version}.`)
    }
    case 'review_startup_added':
      return i18n._(msg`This plugin now starts with Hew.`)
    case 'review_consent_text_changed':
      return i18n._(msg`This plugin's name or description changed.`)
    case 'review_authority_changed':
      return i18n._(msg`A command in this plugin now needs different permission.`)
    case 'review_command_name_taken': {
      const command = value('command', MAX_NAME_CHARS * 2)
      const other = value('other')
      if (command === '' || other === '') return i18n._(msg`A command in this plugin has the same name as one in another plugin.`)
      return i18n._(msg`A command in this plugin has the same name as one in another plugin.
Command:
${command}
Other plugin:
${other}`)
    }
    case 'review_id_changed':
      return i18n._(msg`This plugin's folder now names a different plugin.`)
    case 'review_manifest_unreadable':
      return i18n._(msg`This plugin's hew-plugin.json can't be read.`)
    case 'review_requirements_unmet':
      return i18n._(msg`This plugin now needs a Hew version or other plugins that aren't here.`)
    default:
      return i18n._(msg`This plugin's folder now asks for different permissions.`)
  }
}

/** `names` without `network:` permissions. Hew has no such permission: one
 *  an earlier build stored is never shown, offered or granted. */
export function withoutNetwork(names: readonly string[] | undefined): string[] {
  return (names ?? []).filter((n) => !n.startsWith('network:'))
}
