/**
 * Coverage of the app's wording (GRADUATION-PLAN D35 to D37). Rust reports
 * codes and arguments; `permissionCopy.ts` words what consent shows and
 * `errorCopy.ts` words refusals. These tests read the Rust, shell and page
 * sources, so a code or a refusal name cannot be added without a message.
 */

import { i18n } from '@lingui/core'
import { readdirSync, readFileSync } from 'node:fs'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { requiresPreview } from '../test/requiresPreview'
import { actionFailureText, ERROR_CLASS, errorMessage, namedToast } from './errorCopy'
import { consentLine, permissionText } from './permissionCopy'
import { pluginToast } from './pluginToast'

beforeEach((ctx) => requiresPreview(ctx, 'plugins'))
afterEach(() => vi.restoreAllMocks())

const HERE = dirname(fileURLToPath(import.meta.url))
const ROOT = resolve(HERE, '../../..')
const SHELL = join(ROOT, 'shells/tauri/src-tauri/src/preview_only')
const read = (path: string): string => readFileSync(path, 'utf8')
const consentRs = read(join(ROOT, 'crates/plugin-host/src/consent.rs'))
const errorRs = read(join(ROOT, 'crates/plugin-host/src/error.rs'))
const manifestRs = read(join(ROOT, 'crates/plugin-manifest/src/lib.rs'))

/** Every catalog lookup answers `«source»`, so a string that did not come
 *  through the catalogs is told apart from one that did. */
const markCatalog = (): void => {
  vi.spyOn(i18n, '_').mockImplementation(((d: unknown) => {
    const m = d as { message?: string; id?: string } | string
    return `«${typeof m === 'string' ? m : (m.message ?? m.id)}»`
  }) as typeof i18n._)
}

/** The body of the first block that starts at `head`, braces matched. */
function block(source: string, head: string): string {
  const start = source.indexOf(head)
  expect(start, head).toBeGreaterThanOrEqual(0)
  let depth = 0
  for (let i = source.indexOf('{', start); i < source.length; i++) {
    if (source[i] === '{') depth++
    else if (source[i] === '}' && --depth === 0) return source.slice(start, i + 1)
  }
  throw new Error(`unbalanced: ${head}`)
}

const all = (source: string, pattern: RegExp): string[] => [...source.matchAll(pattern)].map((m) => m[1])

// ---- consent ---------------------------------------------------------------

const REVIEW = "This plugin's folder now asks for different permissions."
/** Every code `ConsentCode::name` may return, with sample args and the
 *  English the app says. */
const LINES: Record<string, [Record<string, string>, string]> = {
  unsigned: [{}, 'Unsigned. Hew cannot tell who made this.'],
  shows_windows: [{}, 'Shows its own windows and panels'],
  listed_at: [{}, 'From the Hew plugin list. Published at:'],
  folder_can_change: [{}, 'The files in this folder can change after you install.'],
  folder_kept: [{}, 'Your folder and its files are left as they are.'],
  replaces: [{ name: 'Old', version: '1.0.0' }, 'Replaces:\nOld v1.0.0\nHew cannot check it is the same author.'],
  reinstall: [{ version: '1.0.0' }, 'Replaces the installed copy of v1.0.0.'],
  review_permissions: [{}, REVIEW],
  review_startup_added: [{}, 'This plugin now starts with Hew.'],
  review_consent_text_changed: [{}, "This plugin's name or description changed."],
  review_authority_changed: [{}, 'A command in this plugin now needs different permission.'],
  review_command_name_taken: [
    { command: 'com.a.run', other: 'Other Tool' },
    'A command in this plugin has the same name as one in another plugin.\nCommand:\ncom.a.run\nOther plugin:\nOther Tool',
  ],
  review_id_changed: [{}, "This plugin's folder now names a different plugin."],
  review_manifest_unreadable: [{}, "This plugin's hew-plugin.json can't be read."],
  review_requirements_unmet: [{}, "This plugin now needs a Hew version or other plugins that aren't here."],
}

describe('consent wording', () => {
  const names = all(/PERMISSION_NAMES: &\[&str\] = &\[([\s\S]*?)\];/.exec(manifestRs)![1], /"([a-z.]+)"/g)

  it('has a catalog message for every permission the manifest knows', () => {
    expect(names.length).toBeGreaterThan(5)
    markCatalog()
    for (const name of names) expect(permissionText(name), name).toMatch(/^«/)
    expect(permissionText('attributes.write:com.x')).toMatch(/^«/)
  })

  it('says each permission as before, whatever text the payload carried', () => {
    expect(permissionText('model.read', 'WIRE')).toBe('Read the model: every object, component, material, tag, and attribute')
    expect(permissionText('files', 'WIRE')).toBe('Ask you to pick files, and save files you choose')
    expect(permissionText('attributes.write:com.x', 'WIRE')).toBe('Store data under the "com.x" namespace')
    expect(permissionText('future.thing', 'Do a‮ future thing')).toBe('Do a future thing')
    expect(permissionText('future.thing')).toBe('future.thing')
    expect(permissionText('network:api.example.com')).not.toContain('checked by Hew')
  })

  it('knows exactly the codes Rust can return', () => {
    const codes = all(block(consentRs, 'impl ConsentCode'), /(?:ConsentCode|Self)::\w+\s*=>\s*"([a-z_]+)"/g)
    expect([...codes].sort()).toEqual(Object.keys(LINES).sort())
  })

  it.each(Object.entries(LINES))('words %s from the catalogs', (code, [args, english]) => {
    expect(consentLine(code, args)).toBe(english)
    markCatalog()
    expect(consentLine(code, args)).toMatch(/^«/)
  })

  it('cleans the plugin-written values of a clash, one to a line', () => {
    const line = consentLine('review_command_name_taken', { command: 'com.a.run‮', other: 'Other\u0007\nTool' })
    expect(line.endsWith('Command:\ncom.a.run\nOther plugin:\nOther Tool')).toBe(true)
  })

  it('leaves permissionCopy.ts the only wording on the page', () => {
    const files = readdirSync(HERE).filter((f) => /\.tsx?$/.test(f) && !/\.test\.|Kit\.|Fake\./.test(f) && !/^(permissionCopy|errorCopy)\.ts$/.test(f))
    for (const file of files) {
      const source = read(join(HERE, file))
      for (const code of ['unsigned', 'shows_windows', 'folder_can_change', 'review_permissions']) {
        expect(source, file).not.toContain(LINES[code][1])
      }
      // The payload's English is for the native dialog, not for the page.
      expect(source, file).not.toMatch(/\.text\s*(\|\||\?\?)\s*permissionText/)
    }
  })

  it('keeps no lint exemption over the wording modules', () => {
    for (const file of ['permissionCopy.ts', 'errorCopy.ts']) {
      expect(read(join(HERE, file)), file).not.toMatch(/\/\* oxlint-disable lingui/)
    }
  })
})

// ---- refusal names ---------------------------------------------------------

/** Every refusal name the page can see, from the sources that make them. */
function pageNames(): Set<string> {
  const names = new Set<string>()
  const add = (list: string[]) => list.forEach((n) => names.add(n))
  add(all(block(errorRs, 'pub fn name'), /=>\s*"([a-z_]+)"/g))
  add(all(block(manifestRs, 'pub fn name(&self)'), /=>\s*"([a-z_]+)"/g))
  for (const file of readdirSync(SHELL).filter((f) => f.endsWith('.rs') && f !== 'tests.rs')) {
    const source = read(join(SHELL, file)).split('\nmod tests {')[0]
    add(all(source, /(?:\brefusal|BusRefusal::new)\(\s*"([a-z_]+)"/g))
  }
  for (const file of readdirSync(HERE).filter((f) => /\.tsx?$/.test(f) && !/\.test\.|Kit\.|Fake\./.test(f))) {
    add(all(read(join(HERE, file)), /new PluginError\(\s*'([a-z_]+)'/g))
  }
  add(['offline', 'network', 'timeout', 'rate_limited', 'http_status', 'too_many_redirects', 'not_https', 'too_large'])
  add(['plugin_bad_input', 'host_capability_missing'])
  // A declined question is an answer, not a refusal, and is never shown.
  return new Set([...names].filter((n) => !n.endsWith('_declined')))
}

const FOLDER_IO = 'The plugin folder could not be changed.'
const NEWER = 'This plugin needs a newer Hew.'
/** `[name, args, English]` for the names D36 translates in full; one row
 *  per situation of a name that has several. */
const PERSON: [string, Record<string, unknown>, string | RegExp][] = [
  ['hew_version_unsupported', { required: '>=99', running: '1.5.0' }, 'This plugin needs Hew >=99, and this is Hew 1.5.0.'],
  ['api_unsupported', { api: 99, supported: 1 }, NEWER],
  ['manifest_version_unsupported', { version: 9, supported: 1 }, NEWER],
  ['install_blocked', { reason: 'Known fault.' }, 'The Hew plugin list blocked this plugin: Known fault.'],
  ['install_not_on_list', {}, 'This version is no longer available.'],
  ['install_hash_mismatch', {}, 'The download did not match the plugin list. Try again later.'],
  ['install_entry_mismatch', {}, 'The plugin list has a mistake for this plugin. Try again later.'],
  ['package_too_large', { files: 4096, file_mb: 32, total_mb: 64 }, /^This package is too large\. A package may hold at most 4,?096 files, 32 MB per file and 64 MB in all\.$/],
  ['package_unreadable', { why: 'unreadable' }, 'This file is not a plugin package Hew can read.'],
  ['package_unreadable', { why: 'not_hewplugin' }, 'This file is not a plugin package. Plugin packages end in .hewplugin.'],
  ['package_unreadable', { why: 'changed', path: 'a.js' }, '"a.js" changed while Hew was reading the folder. Try again.'],
  ['not_a_package', {}, 'Hew installs plugins from .hewplugin files.'],
  ['installed_unreadable', { id: 'com.a', reason: 'bad' }, 'Hew cannot read the record of "com.a" (bad). A newer Hew may have written it; it is left as it is.'],
  ['folder_path_invalid', {}, "Hew can't use this folder because its name, or the name of a folder it is in, has characters Hew can't use. Rename it, then choose it again."],
  ['folder_missing', { path: '/p' }, 'Hew cannot open the plugin\'s folder "/p". It may have been moved or deleted.'],
  ['dependency_missing', { names: ['com.a', 'com.b'] }, 'This needs other plugins first: com.a, com.b.'],
  ['command_name_taken', { command: 'com.a.run' }, 'Another installed plugin already has a command named "com.a.run". Rename this plugin\'s command.'],
  ['not_installed', { id: 'com.a' }, '"com.a" is not installed.'],
  ['no_previous_version', { id: 'com.a' }, '"com.a" has no earlier version to go back to.'],
  ['pending_expired', {}, 'This install waited too long for an answer. Start it again.'],
  ['pending_unknown', {}, 'This install is no longer waiting for an answer. Start it again.'],
  ['pending_stale', {}, 'This plugin changed while the install was waiting. Start the install again.'],
  ['plugin_changed', {}, 'The plugin changed while Hew was asking. Try again.'],
  ['confirmation_open', {}, 'Another confirmation is already open. Answer it first, then try again.'],
  ['too_many_pending', {}, 'Too many installs are waiting for an answer. Finish or cancel one first.'],
  ['developer_mode_off', {}, 'Turn on developer mode in Settings > Plugins to run a plugin from a folder.'],
  ['developer_mode_not_saved', {}, 'Developer mode is off for now, but Hew could not save that, so it may be on again the next time Hew starts.'],
  ['dev_consent_pending', {}, "This plugin's folder changed in a way you need to review. Review the change in Library > Plugins."],
  ['no_review_pending', { id: 'com.a' }, '"com.a" has no change waiting for review.'],
  ['folder_id_changed', { id: 'com.b' }, "The folder's hew-plugin.json now names \"com.b\", another plugin. Change it back, or remove this plugin and install the folder again."],
  ['request_gone', {}, 'That request is no longer waiting.'],
  ['path_not_picked', {}, 'Choose the plugin again with the Install button.'],
  ['io', { why: 'denied' }, FOLDER_IO],
  ['io', { what: 'saved_data' }, "Hew could not write this plugin's saved data. The disk or browser storage may be full or unavailable."],
  ['locks_unavailable', {}, 'This browser cannot keep two tabs from changing plugins at the same time, so plugins cannot be changed here.'],
  ['unsupported', { what: 'list' }, 'This build of Hew cannot read the plugin list.'],
  ['unsupported', { what: 'permission' }, 'This build of Hew cannot say what a permission would allow.'],
  ['plugins_disabled', {}, 'This build of Hew was not given the policy plugins need, so plugins are turned off.'],
  ['no_plugin_dir', {}, 'Hew could not find a folder to keep plugins in.'],
  ['offline', {}, 'You are offline.'],
  ['network', {}, 'Hew could not reach the server.'],
  ['timeout', {}, 'The server took too long to answer.'],
  ['rate_limited', {}, 'The server is limiting requests. Try again later.'],
  ['http_status', { status: 503 }, 'The server answered 503.'],
  ['too_many_redirects', {}, 'The server redirected too many times.'],
  ['not_https', {}, 'The address is not https.'],
  ['too_large', {}, 'The download is too large.'],
  ['plugin_list_invalid', {}, 'Hew could not read the plugin list.'],
  ['storage_quota', { limit_mb: 5 }, "This plugin's saved data would pass 5 MB, the most a plugin may keep."],
  ['storage_unreadable', {}, "Hew cannot read this plugin's saved data; it is left as it is."],
]
/** Translated in full; their wording is the implementer's. */
const PERSON_UNPINNED = ['files_token_invalid', 'host_capability_missing']

const BROKEN = "This plugin can't be installed. Its package has a problem its author needs to fix."

describe('refusal wording', () => {
  const names = pageNames()

  it('places every name the page can see as person, mixed or author', () => {
    expect(names.size).toBeGreaterThan(70)
    expect([...names].filter((n) => !Object.prototype.hasOwnProperty.call(ERROR_CLASS, n)).sort()).toEqual([])
  })

  it('translates the D36 names in full', () => {
    const person = new Set([...PERSON.map(([n]) => n), ...PERSON_UNPINNED])
    for (const name of person) expect(ERROR_CLASS[name], name).toBe('person')
    // A person name without a row here would go unchecked.
    const extra = Object.keys(ERROR_CLASS).filter((n) => ERROR_CLASS[n] === 'person' && !person.has(n))
    const mayBePerson = ['save_failed', 'clipboard_unavailable', 'files_read_failed', 'files_too_large', 'files_too_many', 'files_quota_exceeded', 'clipboard_too_large']
    expect(extra.filter((n) => !mayBePerson.includes(n))).toEqual([])
  })

  it.each(PERSON)('says %s %j from the catalogs', (name, args, english) => {
    const said = errorMessage(name, args, 'WIRE')
    if (typeof english === 'string') expect(said).toBe(english)
    else expect(said).toMatch(english)
    markCatalog()
    expect(errorMessage(name, args, 'WIRE')).toMatch(/^«/)
  })

  it.each(PERSON_UNPINNED)('says %s from the catalogs', (name) => {
    markCatalog()
    expect(errorMessage(name, {}, 'WIRE')).toMatch(/^«/)
  })

  it('keeps the English detail when the message lacks what it needs', () => {
    expect(errorMessage('dependency_missing', {}, 'This needs other plugins first: x.')).toBe('This needs other plugins first: x.')
    expect(errorMessage('hew_version_unsupported', {}, 'WIRE')).toBe('WIRE')
    expect(errorMessage('io', {}, 'WIRE')).toBe('WIRE')
  })

  const MIXED = [
    'reserved_id', 'package_not_store_only', 'package_path_invalid', 'manifest_missing', 'manifest_file_missing',
    'too_many_permissions', 'dependency_cycle',
    ...all(block(manifestRs, 'pub fn name(&self)'), /=>\s*"([a-z_]+)"/g).filter((n) => n !== 'api_unsupported' && n !== 'manifest_version_unsupported'),
  ]

  it.each(MIXED)('shows %s as one translated line with the English under it', (name) => {
    expect(ERROR_CLASS[name]).toBe('mixed')
    const said = errorMessage(name, {}, 'WIRE detail.')
    expect(said.startsWith(BROKEN)).toBe(true)
    expect(said.endsWith('WIRE detail.')).toBe(true)
    markCatalog()
    expect(errorMessage(name, {}, 'WIRE detail.')).toMatch(/^«/)
  })

  it.each(['storage_key_invalid', 'storage_value_invalid', 'document_id_invalid', 'plugin_bad_input', 'unknown'])(
    'shows %s as written, for its author',
    (name) => {
      expect(ERROR_CLASS[name]).toBe('author')
      markCatalog()
      expect(errorMessage(name, {}, 'WIRE')).toBe('WIRE')
    },
  )
})

// ---- the action toast ------------------------------------------------------

const UNFINISHED = 'This action did not finish. Its author needs to fix the plugin.'
const ID = 'com.example.p'
const failed = (data: Record<string, unknown>, code = -32000) => ({ code, message: 'refused', data })

describe('what an action that failed says (fable answer 1)', () => {
  it('translates a refusal the person can act on, from its name and detail', () => {
    const error = failed({ refusal: 'install_blocked', explanation: 'WIRE', detail: { reason: 'Known fault.' } })
    expect(actionFailureText(error, ID)).toBe('The Hew plugin list blocked this plugin: Known fault.')
  })

  it('gives another host refusal one translated line and the English', () => {
    const said = actionFailureText(failed({ refusal: 'plugin_bad_input', explanation: 'WIRE.' }), ID)
    expect(said).toBe(`${UNFINISHED} WIRE.`)
  })

  it('shows what a plugin itself threw as it is', () => {
    markCatalog()
    for (const refusal of [`${ID}.nothing`, 'com.example.lib.too_big']) {
      expect(actionFailureText(failed({ refusal, explanation: 'Select a part first.' }), ID)).toBe('Select a part first.')
    }
  })

  it('translates the missing handler', () => {
    const error = failed({ plugin: ID, method: `${ID}.greet` }, -32601)
    expect(actionFailureText(error, ID)).toBe('The plugin has no handler for this action. Its author needs to fix it.')
    markCatalog()
    expect(actionFailureText(error, ID)).toMatch(/^«/)
  })

  it('frames the name and the text with one catalog message, in the host and in pluginToast', () => {
    expect(namedToast('Parts', 'Done.')).toBe('Parts: Done.')
    markCatalog()
    expect(namedToast('Parts', 'Done.')).toMatch(/^«/)
    expect(pluginToast({ pluginName: 'Parts', text: 'Done.' }).message).toMatch(/^«/)
  })

  it('is what the host uses', () => {
    const host = read(join(HERE, 'hostCore.ts'))
    expect(host).toContain('actionFailureText(')
    expect(host).toContain('namedToast(')
    expect(host).not.toContain('The plugin has no handler for this action')
  })
})

// ---- the boundary ----------------------------------------------------------

describe('the shell boundary', () => {
  it('has no plugin command that answers a refusal as a bare string', () => {
    const offenders: string[] = []
    for (const file of readdirSync(SHELL).filter((f) => f.endsWith('.rs') && f !== 'tests.rs')) {
      const source = read(join(SHELL, file)).split('\nmod tests {')[0]
      for (const m of source.matchAll(/#\[tauri::command[^\]]*\]\s*(?:#\[[^\]]*\]\s*)*(?:pub(?:\([a-z]+\))?\s+)?(?:async\s+)?fn (\w+)[\s\S]*?\{\n/g)) {
        if (/->\s*(?:std::result::)?Result<[\s\S]*,\s*String>\s*\{\n$/.test(m[0])) offenders.push(`${file}: ${m[1]}`)
      }
    }
    expect(offenders).toEqual([])
  })
})
