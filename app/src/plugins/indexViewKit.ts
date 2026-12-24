/* oxlint-disable lingui/no-unlocalized-strings -- test fixtures for the plugin list UI. */
/**
 * Plugin list views and a stand-in installer for the tests of the Plugins UI.
 * Imports no test runner, so it type-checks as app code.
 */

import type { IndexOffer, IndexOfferKind, IndexPlugin, IndexView, Installed, Listed } from './types'

export const MINUTE = 60 * 1000

export function offer(kind: IndexOfferKind, over: Partial<IndexOffer> = {}): IndexOffer {
  return { kind, needsPlugins: [], ...over }
}

export function listedPlugin(id: string, name: string, over: Partial<IndexPlugin> = {}): IndexPlugin {
  const version = over.version ?? '1.2.0'
  return {
    id,
    name,
    description: `${name} does things.`,
    author: { name: `${name} Author` },
    license: 'MIT',
    shop: false,
    version,
    requires: [],
    offer: offer('install', { version }),
    permissions: [],
    optional: [],
    warnings: [],
    ...over,
  }
}

/** A ready view, fetched a minute ago. */
export function indexView(over: Partial<IndexView> = {}): IndexView {
  return { fetchedAt: Date.now() - MINUTE, stale: false, state: 'ready', plugins: [], installed: [], updates: 0, ...over }
}

export function installedRecord(id: string, over: Partial<Installed> = {}): Installed {
  return {
    schema: 1,
    id,
    version: '1.0.0',
    source: { kind: 'index', id, url: 'github:acme/tools' },
    installed_at_ms: 1,
    grant: [],
    optional_granted: [],
    enabled: true,
    startup_allowed: false,
    data_version: 1,
    signer: null,
    ...over,
  }
}

export function installedRow(
  id: string,
  name: string,
  over: Partial<Installed> = {},
  extra: { previous_version?: string | null; kept_newer_version?: string | null; optionalPermissions?: string[] } = {},
): Listed {
  const record = installedRecord(id, over)
  return {
    kind: 'installed',
    installed: record,
    manifest: { id, name, version: record.version, permissions: ['model.read'], optionalPermissions: extra.optionalPermissions },
    previous_version: extra.previous_version ?? null,
    kept_newer_version: extra.kept_newer_version ?? null,
  }
}
