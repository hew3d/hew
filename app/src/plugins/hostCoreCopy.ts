/**
 * What the plugin host itself tells the person (`hostCore.ts`, whose other
 * strings are log lines and replies a plugin reads, in English). Each is
 * worded when it is asked for, in the language in use then.
 */

import { i18n } from '@lingui/core'
import { msg } from '@lingui/core/macro'
import type { BlockReason } from './hostCore'
import { BLOCKED_LINES } from './pluginText'

export function updatedBeforeFinishedText(name: string): string {
  return i18n._(msg`${name} was updated before this finished. Try it again.`)
}

export function noWindowInShopText(name: string): string {
  return i18n._(msg`${name} cannot open a window in Shop Mode.`)
}

/** `path`: where the PDF that no program opened was saved. */
export function pdfUnopenedText(path: string): string {
  return i18n._(msg`The PDF was saved, but no program could open it. It is at ${path}`)
}

/** The notice of a plugin that stopped. Shop Mode has no Library > Plugins. */
export function stoppedWorkingText(name: string, shop: boolean): string {
  return shop
    ? i18n._(msg`${name} stopped working. Reload the page to start it again.`)
    : i18n._(msg`${name} stopped working. To start it again, turn it off and on in Library > Plugins.`)
}

export function reloadLabel(): string {
  return i18n._(msg`Reload`)
}

export function cannotRunText(name: string, reason: BlockReason): string {
  const why = i18n._(BLOCKED_LINES[reason])
  return i18n._(msg`${name} cannot run right now. ${why}`)
}

export function didNotStartText(name: string): string {
  return i18n._(msg`${name} did not start, so this did not run. Try again.`)
}

/** `reason` is the plugin list's own, and may be empty. */
export function turnedOffText(name: string, reason: string): string {
  return reason === '' ? i18n._(msg`Hew turned off ${name}.`) : i18n._(msg`Hew turned off ${name}. ${reason}`)
}
