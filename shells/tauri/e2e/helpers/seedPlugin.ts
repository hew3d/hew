/**
 * The installed form of a plugin, written straight into a plugin folder: the
 * desktop installs a package only from native dialogs, which WebDriver cannot
 * drive.
 */

import { cpSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'

/** Writes the plugin in `source`, installed and enabled, under `pluginDir`
 *  (the folder `HEW_PLUGIN_DIR` names). */
export function seedPlugin(pluginDir: string, source: string): void {
  const manifest = readFileSync(join(source, 'hew-plugin.json'), 'utf8')
  const { id, version, permissions } = JSON.parse(manifest) as { id: string; version: string; permissions: string[] }
  const folder = join(pluginDir, id)
  mkdirSync(folder, { recursive: true })
  cpSync(source, join(folder, 'files'), { recursive: true })
  writeFileSync(join(folder, 'hew-plugin.json'), manifest)
  writeFileSync(
    join(folder, 'installed.json'),
    JSON.stringify({
      schema: 1,
      id,
      version,
      source: { kind: 'file', name: `${id}.hewplugin` },
      installed_at_ms: 0,
      grant: permissions,
      enabled: true,
      data_version: 0,
    }),
  )
}
