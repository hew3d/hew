/**
 * What the app says for a refusal. Rust and the web store report a name with
 * its arguments and today's English (`{name, args, detail}`); this module
 * words it (GRADUATION-PLAN D35 to D37).
 *
 *  - person: the person can act without editing the package. Translated.
 *  - mixed: the package is broken. One translated line, the English under it.
 *  - author: for the plugin's author, a program or the log. The English.
 *
 * A coverage test reads the Rust, shell and page sources and fails when a
 * name is missing from `ERROR_CLASS`.
 */

import { i18n } from '@lingui/core'
import { msg } from '@lingui/core/macro'
import type { MessageDescriptor } from '@lingui/core'
import { cleanText } from './pluginText'

export type ErrorClass = 'person' | 'mixed' | 'author'

export type ErrorArgs = Readonly<Record<string, unknown>>

/** The longest argument shown; a path is the longest one. */
const MAX_ARG_CHARS = 512

/** A string or number argument, cleaned; undefined when it is missing. */
function arg(args: ErrorArgs, key: string): string | undefined {
  const value = args[key]
  if (typeof value === 'number') return String(value)
  if (typeof value !== 'string') return undefined
  const clean = cleanText(value, MAX_ARG_CHARS)
  return clean === '' ? undefined : clean
}

function names(args: ErrorArgs): string | undefined {
  const list = args.names
  if (!Array.isArray(list) || list.length === 0) return undefined
  return list.map((n) => cleanText(String(n), 128)).join(', ')
}

/** The message for one situation, or null when the arguments it needs are
 *  not there. */
type Wording = (args: ErrorArgs) => MessageDescriptor | null

const fixed = (message: MessageDescriptor): Wording => () => message

const NEWER_HEW = msg`This plugin needs a newer Hew.`

const PERSON: Record<string, Wording> = {
  hew_version_unsupported: (a) => {
    const required = arg(a, 'required')
    const running = arg(a, 'running')
    if (required === undefined || running === undefined) return null
    return msg`This plugin needs Hew ${required}, and this is Hew ${running}.`
  },
  api_unsupported: fixed(NEWER_HEW),
  manifest_version_unsupported: fixed(NEWER_HEW),
  install_blocked: (a) => {
    const reason = arg(a, 'reason')
    return reason === undefined ? null : msg`The Hew plugin list blocked this plugin: ${reason}`
  },
  install_not_on_list: fixed(msg`This version is no longer available.`),
  install_hash_mismatch: fixed(msg`The download did not match the plugin list. Try again later.`),
  install_entry_mismatch: fixed(msg`The plugin list has a mistake for this plugin. Try again later.`),
  package_too_large: (a) => {
    const files = a.files
    const fileMb = a.file_mb
    const totalMb = a.total_mb
    if (typeof files !== 'number' || typeof fileMb !== 'number' || typeof totalMb !== 'number') return null
    return a.what === 'folder'
      ? msg`This folder is too large to install as a plugin: at most ${files} files, ${fileMb} MB in one file and ${totalMb} MB in all.`
      : msg`This package is too large. A package may hold at most ${files} files, ${fileMb} MB per file and ${totalMb} MB in all.`
  },
  package_unreadable: (a) => {
    if (a.why === 'unreadable') return msg`This file is not a plugin package Hew can read.`
    if (a.why === 'not_hewplugin') return msg`This file is not a plugin package. Plugin packages end in .hewplugin.`
    const path = arg(a, 'path')
    return a.why === 'changed' && path !== undefined ? msg`"${path}" changed while Hew was reading the folder. Try again.` : null
  },
  not_a_package: fixed(msg`Hew installs plugins from .hewplugin files.`),
  installed_unreadable: (a) => {
    const id = arg(a, 'id')
    const reason = arg(a, 'reason')
    if (id === undefined || reason === undefined) return null
    return msg`Hew cannot read the record of "${id}" (${reason}). A newer Hew may have written it; it is left as it is.`
  },
  folder_path_invalid: fixed(
    msg`Hew can't use this folder because its name, or the name of a folder it is in, has characters Hew can't use. Rename it, then choose it again.`,
  ),
  folder_missing: (a) => {
    const path = arg(a, 'path')
    return path === undefined ? null : msg`Hew cannot open the plugin's folder "${path}". It may have been moved or deleted.`
  },
  dependency_missing: (a) => {
    const plugins = names(a)
    return plugins === undefined ? null : msg`This needs other plugins first: ${plugins}.`
  },
  command_name_taken: (a) => {
    const command = arg(a, 'command')
    return command === undefined
      ? null
      : msg`Another installed plugin already has a command named "${command}". Rename this plugin's command.`
  },
  not_installed: (a) => {
    const id = arg(a, 'id')
    return id === undefined ? null : msg`"${id}" is not installed.`
  },
  no_previous_version: (a) => {
    const id = arg(a, 'id')
    return id === undefined ? null : msg`"${id}" has no earlier version to go back to.`
  },
  pending_expired: fixed(msg`This install waited too long for an answer. Start it again.`),
  pending_unknown: fixed(msg`This install is no longer waiting for an answer. Start it again.`),
  pending_stale: fixed(msg`This plugin changed while the install was waiting. Start the install again.`),
  plugin_changed: fixed(msg`The plugin changed while Hew was asking. Try again.`),
  confirmation_open: fixed(msg`Another confirmation is already open. Answer it first, then try again.`),
  too_many_pending: fixed(msg`Too many installs are waiting for an answer. Finish or cancel one first.`),
  developer_mode_off: fixed(msg`Turn on developer mode in Settings > Plugins to run a plugin from a folder.`),
  developer_mode_not_saved: fixed(
    msg`Developer mode is off for now, but Hew could not save that, so it may be on again the next time Hew starts.`,
  ),
  dev_consent_pending: fixed(
    msg`This plugin's folder changed in a way you need to review. Review the change in Library > Plugins.`,
  ),
  no_review_pending: (a) => {
    const id = arg(a, 'id')
    return id === undefined ? null : msg`"${id}" has no change waiting for review.`
  },
  folder_id_changed: (a) => {
    const id = arg(a, 'id')
    return id === undefined
      ? null
      : msg`The folder's hew-plugin.json now names "${id}", another plugin. Change it back, or remove this plugin and install the folder again.`
  },
  request_gone: fixed(msg`That request is no longer waiting.`),
  path_not_picked: fixed(msg`Choose the plugin again with the Install button.`),
  io: (a) => {
    if (a.what === 'saved_data') {
      return msg`Hew could not write this plugin's saved data. The disk or browser storage may be full or unavailable.`
    }
    return arg(a, 'why') === undefined ? null : msg`The plugin folder could not be changed.`
  },
  locks_unavailable: fixed(
    msg`This browser cannot keep two tabs from changing plugins at the same time, so plugins cannot be changed here.`,
  ),
  unsupported: (a) => {
    if (a.what === 'list') return msg`This build of Hew cannot read the plugin list.`
    if (a.what === 'permission') return msg`This build of Hew cannot say what a permission would allow.`
    return a.what === 'change' ? msg`Permissions cannot be changed here.` : null
  },
  plugins_disabled: fixed(msg`This build of Hew was not given the policy plugins need, so plugins are turned off.`),
  no_plugin_dir: fixed(msg`Hew could not find a folder to keep plugins in.`),
  offline: fixed(msg`You are offline.`),
  network: fixed(msg`Hew could not reach the server.`),
  timeout: fixed(msg`The server took too long to answer.`),
  rate_limited: fixed(msg`The server is limiting requests. Try again later.`),
  http_status: (a) => {
    const status = arg(a, 'status')
    return status === undefined ? null : msg`The server answered ${status}.`
  },
  too_many_redirects: fixed(msg`The server redirected too many times.`),
  not_https: fixed(msg`The address is not https.`),
  too_large: fixed(msg`The download is too large.`),
  plugin_list_invalid: fixed(msg`Hew could not read the plugin list.`),
  storage_quota: (a) => {
    const limit = arg(a, 'limit_mb')
    return limit === undefined ? null : msg`This plugin's saved data would pass ${limit} MB, the most a plugin may keep.`
  },
  storage_unreadable: fixed(msg`Hew cannot read this plugin's saved data; it is left as it is.`),
  files_token_invalid: fixed(msg`This save is no longer open. Start the save again.`),
  host_capability_missing: fixed(msg`This copy of Hew cannot do what this plugin asked for.`),
  save_failed: fixed(msg`The file could not be saved.`),
  files_read_failed: fixed(msg`A picked file could not be read.`),
  files_too_large: (a) => (a.what === 'pdf' ? msg`A PDF may be at most 64 MiB.` : msg`A file is too large.`),
  files_too_many: fixed(msg`Too many files were picked.`),
  files_quota_exceeded: fixed(msg`The plugin has too much data waiting to be handled. Try again when its earlier calls are done.`),
  clipboard_unavailable: fixed(msg`The clipboard could not be used.`),
  clipboard_too_large: fixed(msg`The clipboard text is over 1 MiB.`),
}

const MIXED = [
  'reserved_id',
  'reserved_plugin_id',
  'package_not_store_only',
  'package_path_invalid',
  'manifest_missing',
  'manifest_file_missing',
  'manifest_malformed',
  'manifest_unknown_field',
  'manifest_invalid_path',
  'manifest_no_entry',
  'too_many_permissions',
  'dependency_cycle',
  'invalid_id',
  'invalid_plugin_id',
  'device_plugin_id',
  'name_too_long',
  'unknown_permission',
  'permission_too_broad',
  'duplicate_permission',
  'activation_reason_required',
  'invalid_command_id',
  'duplicate_command',
  'too_many_commands',
  'invalid_schema',
  'duplicate_requirement',
  'self_requirement',
  'invalid_contribution_id',
  'duplicate_contribution',
  'too_many_contributions',
  'text_too_long',
  'icon_not_svg',
  'unknown_target',
  'when_invalid',
  'unknown_item',
  'unknown_menu_root',
  'menu_separator_misplaced',
  'window_size_invalid',
  'invalid_extension',
  'executable_extension',
]

const AUTHOR = [
  'bad_request_token',
  'console_rate_limited',
  'document_id_invalid',
  'files_extension_refused',
  'files_format_unknown',
  'invalid_level',
  'invalid_params',
  'invalid_state',
  'linux_link_preconnect',
  'menu_bad_id',
  'menu_too_large',
  'menu_unknown_root',
  'no_user_activation',
  'not_a_developer_folder',
  'not_a_pdf',
  'plugin_bad_input',
  'plugin_blocked',
  'plugin_stopped',
  'plugin_turned_off',
  'plugins_off',
  'reload_too_soon',
  'report_too_often',
  'request_dismissed',
  'request_waiting',
  'storage_key_invalid',
  'storage_value_invalid',
  'too_many_lines',
  'unknown',
  'window_not_allowed',
]

export const ERROR_CLASS: Readonly<Record<string, ErrorClass>> = Object.fromEntries([
  ...Object.keys(PERSON).map((n) => [n, 'person']),
  ...MIXED.map((n) => [n, 'mixed']),
  ...AUTHOR.map((n) => [n, 'author']),
])

const classOf = (name: string): ErrorClass =>
  Object.prototype.hasOwnProperty.call(ERROR_CLASS, name) ? ERROR_CLASS[name] : 'author'

/** What the app says for the refusal `name`. `detail` is its English, shown
 *  for an author name and when a message lacks what it needs. */
export function errorMessage(name: string, args: ErrorArgs, detail: string): string {
  switch (classOf(name)) {
    case 'person': {
      const message = PERSON[name](args)
      return message === null ? detail : i18n._(message)
    }
    case 'mixed': {
      const broken = i18n._(msg`This plugin can't be installed. Its package has a problem its author needs to fix.`)
      return `${broken}\n${detail}`
    }
    default:
      return detail
  }
}

/** A toast about a plugin: its name first, so it cannot pass for Hew's. */
export function namedToast(name: string, text: string): string {
  return i18n._(msg`${name}: ${text}`)
}

/** Refusals the host itself raises for an action, which the person can act
 *  on and no store or Rust source names. */
const ACTION_REFUSALS: Record<string, MessageDescriptor> = {
  plugin_unavailable: msg`This plugin is not running. Start it or reload it, then try again.`,
  document_busy: msg`A plugin is working on this document. Try again when it is done.`,
}

/** The error of an action's reply, as far as its toast reads it. */
export interface ActionError {
  code?: unknown
  message?: unknown
  data?: Record<string, unknown>
}

/** What the person is told when an action of the plugin `pluginId` failed.
 *  The reply the plugin received is not changed. */
export function actionFailureText(error: ActionError, pluginId: string): string {
  const data = error.data ?? {}
  const explanation = data.explanation
  const text = typeof explanation === 'string' && explanation !== '' ? explanation : String(error.message)
  if (error.code === -32601 && data.plugin === pluginId) {
    return i18n._(msg`The plugin has no handler for this action. Its author needs to fix it.`)
  }
  const unfinished = (): string => i18n._(msg`This action did not finish. Its author needs to fix the plugin.`)
  // The plugin failed on it; the reply's own words are for programs.
  if (data.reason === 'crashed') return unfinished()
  const refusal = data.refusal
  // No refusal name, or one with a dot: what a plugin's own code threw.
  if (typeof refusal !== 'string' || refusal.includes('.')) return text
  if (Object.prototype.hasOwnProperty.call(ACTION_REFUSALS, refusal)) return i18n._(ACTION_REFUSALS[refusal])
  if (classOf(refusal) === 'person') {
    const args = typeof data.detail === 'object' && data.detail !== null ? (data.detail as ErrorArgs) : {}
    return errorMessage(refusal, args, text)
  }
  return `${unfinished()} ${text}`
}
