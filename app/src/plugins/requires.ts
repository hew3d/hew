/**
 * Which installed plugins require which, for the uninstall question, the
 * on/off switch and the web store. The kernel judges version ranges.
 */

import type { Listed, PluginManifest } from './types'

type InstalledRow = Pick<Extract<Listed, { kind: 'installed' }>, 'installed' | 'manifest'> & { kind?: 'installed' }
type Row = InstalledRow | Extract<Listed, { kind: 'unreadable' }>

const installedOnly = (rows: readonly Row[]): InstalledRow[] => rows.flatMap((r) => (r.kind === 'unreadable' ? [] : [r]))

/** Turned-on plugins that require `id`, directly or through others (one that
 *  is off still links them), sorted by id. */
export function enabledDependents(rows: readonly Row[], id: string): string[] {
  const all = installedOnly(rows)
  const reached = new Set([id])
  const queue = [id]
  while (queue.length > 0) {
    const required = queue.pop() as string
    for (const r of all) {
      if (reached.has(r.installed.id) || !(r.manifest.requires ?? []).some((q) => q.id === required)) continue
      reached.add(r.installed.id)
      queue.push(r.installed.id)
    }
  }
  return all
    .filter((r) => r.installed.enabled && r.installed.id !== id && reached.has(r.installed.id))
    .map((r) => r.installed.id)
    .sort()
}

/** The ids `manifest` requires that are not installed and turned on. */
export function missingRequirements(rows: readonly Row[], manifest: PluginManifest): string[] {
  const on = new Set(installedOnly(rows).flatMap((r) => (r.installed.enabled ? [r.installed.id] : [])))
  return (manifest.requires ?? []).map((q) => q.id).filter((id) => !on.has(id))
}
