/* oxlint-disable lingui/no-unlocalized-strings -- plugin copy; English only until the feature graduates. */
/**
 * What a folder plugin says about itself in place of its run status: needs
 * developer mode, a change waiting for review, a manifest or folder Hew
 * cannot read.
 */

import { needsConsent, type Listed } from './types'

/** Why a folder plugin waits for a review, in plain words, beyond the line
 *  that says it does. */
const REVIEW_REASONS: Readonly<Record<string, string>> = {
  startup_added: 'It now asks to start whenever Hew starts.',
  id_changed: 'Its hew-plugin.json now names a different plugin.',
  requirements_unmet: "It now needs a Hew version or other plugins that aren't here.",
  consent_text_changed: 'Its name, or the reason it gives for starting with Hew, changed.',
  authority_changed: 'What its commands may do, or what it adds to Hew, changed.',
  command_name_taken: "One of its commands now has the same name as another plugin's command. Rename it in hew-plugin.json.",
}

/** Why a folder cannot be watched, from `plugins-dev-changed`. */
const FOLDER_PROBLEMS: Readonly<Record<string, string>> = {
  folder_missing: "Hew can't find this plugin's folder.",
  package_path_invalid: "Hew can't read this plugin's folder: a name in it isn't allowed, or it holds a link.",
  package_too_large: "This plugin's folder holds too many files, or too much data, for a plugin.",
  main_missing: "Hew can't find this plugin's main file.",
  folder_not_checked: "Hew is still checking this plugin's folder. It starts once the check is done. If this stays, the folder may be on a drive that isn't answering.",
}

/** What a folder plugin's row says about it, if anything. */
export function folderState(
  l: Extract<Listed, { kind: 'installed' }>,
  devMode: boolean | null,
  problem: string | undefined,
): { lines: string[]; review: boolean; data?: { label: string; value: string } } | null {
  if (l.installed.source.kind !== 'dir') return null
  if (devMode === false) return { lines: ['Needs developer mode'], review: false }
  if (needsConsent(l.installed)) {
    // Nothing to review while the file cannot be read: fixing it is enough.
    if (l.installed.needs_consent_reason === 'manifest_unreadable') {
      return { lines: ["Hew can't read this plugin's hew-plugin.json. Fix the file and it starts again."], review: false }
    }
    const why = typeof l.installed.needs_consent_reason === 'string' ? REVIEW_REASONS[l.installed.needs_consent_reason] : undefined
    const reason = l.installed.needs_consent_reason
    const first =
      reason === 'permissions_changed' || why === undefined
        ? "This plugin's folder now asks for different permissions."
        : "This plugin's folder changed in a way you need to review."
    return { lines: [first, ...(why === undefined ? [] : [why])], review: true }
  }
  if (problem === 'main_missing' && typeof l.manifest.main === 'string') {
    return { lines: [FOLDER_PROBLEMS.main_missing], review: false, data: { label: 'Main file', value: l.manifest.main } }
  }
  if (problem !== undefined) {
    return { lines: [FOLDER_PROBLEMS[problem] ?? "Hew can't watch this plugin's folder right now."], review: false }
  }
  return null
}
