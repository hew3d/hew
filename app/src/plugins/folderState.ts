/**
 * What a folder plugin says about itself in place of its run status: needs
 * developer mode, a change waiting for review, a manifest or folder Hew
 * cannot read.
 */

import { i18n } from '@lingui/core'
import { msg } from '@lingui/core/macro'
import type { MessageDescriptor } from '@lingui/core'
import { ERROR_CLASS, errorMessage } from './errorCopy'
import { consentLine } from './permissionCopy'
import { cleanText } from './pluginText'
import { needsConsent, type Listed, type ReviewBlock } from './types'

/** Why a folder plugin waits for a review, in plain words, beyond the line
 *  that says it does. */
const REVIEW_REASONS: Readonly<Record<string, MessageDescriptor>> = {
  startup_added: msg`It now asks to start whenever Hew starts.`,
  id_changed: msg`Its hew-plugin.json now names a different plugin.`,
  requirements_unmet: msg`It now needs a Hew version or other plugins that aren't here.`,
  consent_text_changed: msg`Its name, or the reason it gives for starting with Hew, changed.`,
  authority_changed: msg`What its commands may do, or what it adds to Hew, changed.`,
  command_name_taken: msg`One of its commands now has the same name as another plugin's command. Rename it in hew-plugin.json.`,
}

/** Why a folder cannot be watched, from `plugins-dev-changed`. */
const FOLDER_PROBLEMS: Readonly<Record<string, MessageDescriptor>> = {
  folder_missing: msg`Hew can't find this plugin's folder.`,
  package_path_invalid: msg`Hew can't read this plugin's folder: a name in it isn't allowed, or it holds a link.`,
  package_too_large: msg`This plugin's folder holds too many files, or too much data, for a plugin.`,
  main_missing: msg`Hew can't find this plugin's main file.`,
  folder_not_checked: msg`Hew is still checking this plugin's folder. It starts once the check is done. If this stays, the folder may be on a drive that isn't answering.`,
}

/** What a folder plugin's hew-plugin.json is told when Hew will not take it.
 *  The file is the folder's own, so this says to fix the file, not that a
 *  package cannot be installed. */
const MANIFEST_REFUSED = msg`Hew won't accept hew-plugin.json as it is. Fix the file and it is checked again.`

/** Why the waiting change cannot be accepted. */
function blockLines(block: ReviewBlock, nameOf: (id: string) => string): string[] {
  if (block.reason === 'refused') return refusedLines(block.refusal, cleanText(block.detail, 512))
  return [blockLine(block, nameOf)]
}

/** A refusal of a folder's manifest. A mixed refusal reads as a package
 *  problem everywhere else, so an installed folder gets the file line with
 *  the English detail under it instead. */
function refusedLines(refusal: string, detail: string): string[] {
  if (ERROR_CLASS[refusal] === 'mixed') return [i18n._(MANIFEST_REFUSED), detail]
  return errorMessage(refusal, {}, detail).split('\n')
}

function blockLine(block: Exclude<ReviewBlock, { reason: 'refused' }>, nameOf: (id: string) => string): string {
  switch (block.reason) {
    case 'id_changed':
      return i18n._(REVIEW_REASONS.id_changed)
    case 'needs_hew':
      return i18n._(msg`Cannot accept the change: needs a newer Hew.`)
    case 'needs_plugin': {
      const names = block.names.map(nameOf).join(', ')
      return i18n._(msg`Cannot accept the change: needs ${names}.`)
    }
    case 'command_name_taken': {
      const name = cleanText(block.name, 256)
      return i18n._(msg`Cannot accept the change: command name "${name}" is taken.`)
    }
  }
}

/** What a folder plugin's row says about it, if anything. */
export function folderState(
  l: Extract<Listed, { kind: 'installed' }>,
  devMode: boolean | null,
  problem: string | undefined,
  nameOf: (id: string) => string = (id) => id,
): { lines: string[]; review: boolean; data?: { label: string; value: string } } | null {
  if (l.installed.source.kind !== 'dir') return null
  if (devMode === false) return { lines: [i18n._(msg`Needs developer mode`)], review: false }
  if (needsConsent(l.installed)) {
    // Nothing to review while the file cannot be read: fixing it is enough.
    if (l.installed.needs_consent_reason === 'manifest_unreadable') {
      return { lines: [i18n._(msg`Hew can't read this plugin's hew-plugin.json. Fix the file and it starts again.`)], review: false }
    }
    const block = l.review_block ?? null
    if (block !== null) return { lines: [i18n._(msg`This plugin's folder changed.`), ...blockLines(block, nameOf)], review: false }
    // A refused manifest has nothing to review: its author fixes the file.
    if (l.installed.needs_consent_reason === 'package_refused') return { lines: [i18n._(MANIFEST_REFUSED)], review: false }
    const reason = l.installed.needs_consent_reason
    const why = typeof reason === 'string' ? REVIEW_REASONS[reason] : undefined
    // What the record was marked for may have been put right since.
    const stale = l.review_block === null && (reason === 'requirements_unmet' || reason === 'command_name_taken')
    const first =
      reason === 'permissions_changed' || why === undefined
        ? consentLine('review_permissions')
        : i18n._(msg`This plugin's folder changed in a way you need to review.`)
    return { lines: [first, ...(why === undefined || stale ? [] : [i18n._(why)])], review: true }
  }
  if (problem === 'main_missing' && typeof l.manifest.main === 'string') {
    return {
      lines: [i18n._(FOLDER_PROBLEMS.main_missing)],
      review: false,
      data: { label: i18n._(msg`Main file`), value: l.manifest.main },
    }
  }
  if (problem !== undefined) {
    const known = FOLDER_PROBLEMS[problem]
    const line = known === undefined ? i18n._(msg`Hew can't watch this plugin's folder right now.`) : i18n._(known)
    return { lines: [line], review: false }
  }
  return null
}
