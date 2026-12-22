/**
 * The rules a file name is held to before Hew offers or takes it (P3-4).
 * The desktop shell holds the same rules (`preview_only/plugin_files.rs`).
 */

import { i18n } from '@lingui/core'
import { msg } from '@lingui/core/macro'

/** Extensions no format may name and no chosen file may end in: the
 *  manifest parser's list (`crates/plugin-manifest/src/contributions.rs`). */
export const EXECUTABLE_EXTENSIONS: readonly string[] = [
  'exe', 'bat', 'cmd', 'com', 'scr', 'msi', 'msp', 'ps1', 'psm1', 'sh', 'bash', 'zsh', 'app', 'command', 'jar', 'vbs', 'vbe', 'js',
  'jse', 'wsf', 'wsh', 'hta', 'pif', 'cpl', 'msc', 'reg', 'scf', 'url', 'lnk', 'dll', 'dylib', 'so', 'terminal', 'tool', 'pkg',
  'desktop',
]

/** The longest file name Hew suggests, in UTF-8 bytes. */
const MAX_NAME_BYTES = 255

/** What stands in for a name that cleans away: the default name a save
 *  dialog shows. */
const fallbackName = (): string => i18n._(msg`file`)

/** The names Windows opens as a device, whatever follows the first dot. */
const DEVICE = /^(con|prn|aux|nul|conin\$|conout\$|(com|lpt)[0-9¹²³])$/i

/** The last extension of `name`, lowercase, or null when it has no dot. */
function extensionOf(name: string): string | null {
  const dot = name.lastIndexOf('.')
  return dot < 0 ? null : name.slice(dot + 1).toLowerCase()
}

/** `name` without the dots and spaces at its end, which Windows drops. */
const trimEnd = (name: string): string => name.replace(/[. ]+$/, '')

/** Whether a file called `name` is one the system may run. */
export function isExecutableName(name: string): boolean {
  const extension = extensionOf(trimEnd(name))
  return extension !== null && EXECUTABLE_EXTENSIONS.includes(extension)
}

const bytes = (text: string): number => new TextEncoder().encode(text).length

/** The first `max` UTF-8 bytes of `text`, cut between characters. */
function cutBytes(text: string, max: number): string {
  let out = ''
  let used = 0
  for (const c of text) {
    used += bytes(c)
    if (used > max) break
    out += c
  }
  return out
}

/**
 * What is left of a file name a plugin suggests: no folder, no control or
 * direction character, none of the characters a file system refuses, no dot
 * or space at either end, no Windows device name, at most 255 bytes with
 * its extension kept. Never empty.
 */
export function sanitizeSuggestedName(given: string): string {
  let name = given.split(/[/\\]/).pop() ?? ''
  name = name.replace(/^[A-Za-z]:/, '')
  name = name.replace(/[\p{Cc}\p{Cf}\p{Cs}\u2028\u2029<>:"|?*]/gu, '')
  name = trimEnd(name.replace(/^[. ]+/, ''))
  if (name === '') return fallbackName()
  if (DEVICE.test(name.split('.')[0].trim())) name = `_${name}`
  if (bytes(name) > MAX_NAME_BYTES) {
    const dot = name.lastIndexOf('.')
    const suffix = dot > 0 && bytes(name.slice(dot)) < MAX_NAME_BYTES / 2 ? name.slice(dot) : ''
    const stem = cutBytes(name.slice(0, name.length - suffix.length), MAX_NAME_BYTES - bytes(suffix))
    name = trimEnd(stem + suffix)
  }
  return name
}

/**
 * `sanitizeSuggestedName`, then the `.pdf` extension (kept when already
 * there, in any case), the whole at most 255 bytes. Never an executable
 * name, since it always ends in `.pdf`.
 */
export function withPdfExtension(given: string): string {
  const name = sanitizeSuggestedName(given)
  if (name.toLowerCase().endsWith('.pdf') && name.length > '.pdf'.length) return name
  const stem = trimEnd(cutBytes(name, MAX_NAME_BYTES - '.pdf'.length))
  return `${stem === '' ? fallbackName() : stem}.pdf`
}

/** The first of `formats` that lists `name`'s extension, in any case; null
 *  when none does, and for an executable name whatever they list. */
export function formatForName<F extends { extensions: readonly string[] }>(name: string, formats: readonly F[]): F | null {
  const extension = extensionOf(name)
  if (extension === null || isExecutableName(name)) return null
  return formats.find((f) => f.extensions.some((e) => e.toLowerCase() === extension)) ?? null
}
