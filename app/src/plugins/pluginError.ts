/**
 * Refusals from the install store. The shell and the kernel throw
 * `{name, args, detail}`; the web store throws `PluginError` itself. The
 * page keeps the name for branching and words it through `errorCopy.ts`.
 * A `"name: text"` or `"INSTALL_<NAME>: text"` string is still read.
 */

import * as LogStore from '../log/LogStore'
import { errorMessage, type ErrorArgs } from './errorCopy'

export class PluginError extends Error {
  /** The refusal name, snake_case (`reserved_id`, `package_not_store_only`). */
  readonly refusal: string
  /** What the message for `refusal` needs. */
  readonly args: ErrorArgs
  constructor(refusal: string, text: string, args: ErrorArgs = {}) {
    super(text)
    this.name = 'PluginError'
    this.refusal = refusal
    this.args = args
  }
}

const PREFIXED = /^([A-Za-z][A-Za-z0-9_]*): ([\s\S]*)$/

/** Whether `e` is the object the shell and the kernel throw. */
function isReport(e: unknown): e is { name: string; args?: unknown; detail: string } {
  if (typeof e !== 'object' || e === null || e instanceof Error) return false
  const r = e as Record<string, unknown>
  return typeof r.name === 'string' && typeof r.detail === 'string'
}

/** Turns whatever a command or the kernel threw into a `PluginError`. */
export function toPluginError(e: unknown): PluginError {
  if (e instanceof PluginError) return e
  if (isReport(e)) {
    const args = typeof e.args === 'object' && e.args !== null ? (e.args as ErrorArgs) : {}
    return new PluginError(e.name, e.detail, args)
  }
  const raw = typeof e === 'string' ? e : e instanceof Error ? e.message : String(e)
  const m = PREFIXED.exec(raw)
  if (m === null) return new PluginError('unknown', raw)
  let name = m[1]
  if (name === name.toUpperCase()) {
    name = name.replace(/^(INSTALL|MANIFEST)_/, '').toLowerCase()
  }
  return new PluginError(name, m[2])
}

/** The sentence to show a person. */
export function errorText(e: unknown): string {
  const { refusal, args, message } = toPluginError(e)
  return errorMessage(refusal, args, message)
}

/** Anything thrown, as one English line for the log. */
export function errorForLog(e: unknown): string {
  return isReport(e) ? `${e.name}: ${e.detail}` : String(e)
}

/**
 * Writes the one `plugins` log line for a refusal the pane or the Shop sheet
 * shows: the code, and the plugin id where the screen knows it. Nothing else
 * goes in, no address, block reason or list or package text. A `*_declined`
 * answer is an answer, not a refusal, and writes nothing.
 */
export function logRefusal(e: unknown, id?: string): void {
  const { refusal } = toPluginError(e)
  if (refusal.endsWith('_declined')) return
  LogStore.log.warn('plugins', id === undefined ? `[${refusal}]` : `[${refusal}] ${id}`)
}
