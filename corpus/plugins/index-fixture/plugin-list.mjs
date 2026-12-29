// Writes the fixture's plugin list and its two `web:` sources for a base URL,
// the way the catalog would publish them (plugin-list.json, I11; a source's
// hew.json `plugins` array, section 9 of the design). The packages and the
// icon come from packages/ and src/ beside this file (run build.mjs first).
//
//   node plugin-list.mjs --out <dir> [--base https://host] [--held id@ver]
//        [--block id[@ver]] [--drop-source core|shop] [--unlist id]
//        [--drop-version id@ver] [--wrong-hash id@ver]
//
// --held       the version is listed with status "held" (Hew ignores it)
// --block      a block on the whole id, or on one version
// --drop-source  the source leaves plugins.json: its plugins stay listed
//              with listed: false and its hew.json is not served
// --unlist     the plugin's listed flag is false (the source still lists it)
// --drop-version the version leaves the list and its source's index
// --wrong-hash the package is served with bytes other than its listed sha256
//
// `generate()` returns the same files in memory, for the browser suite, which
// may add packages of its own to a source (`extra`).
import { createHash } from 'node:crypto'
import { mkdirSync, readdirSync, readFileSync, writeFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'

const HERE = dirname(fileURLToPath(import.meta.url))
export const DEFAULT_BASE = 'https://plugins.example.test'
const BUILT = '2026-12-11T00:00:00Z'
const SEEN = '2026-12-10T00:00:00Z'
const AUTHOR = { name: 'Hew fixtures' }
const LICENSE = 'MIT'

// The two sources, and the plugins each one lists.
const SOURCES = [
  { name: 'core', plugins: ['alpha', 'beta', 'gamma'] },
  { name: 'shop', plugins: ['sheets'] },
]

const sha256 = (bytes) => createHash('sha256').update(bytes).digest('hex')
const semverKey = (v) => v.split('.').map(Number)
const byVersionDesc = (a, b) => {
  const x = semverKey(a)
  const y = semverKey(b)
  for (let i = 0; i < 3; i++) if (x[i] !== y[i]) return y[i] - x[i]
  return 0
}

function read(path) {
  return readFileSync(join(HERE, path))
}

/** Every version on disk for a plugin id, newest first, with its manifest and package. */
function versionsOf(id) {
  return readdirSync(join(HERE, 'src', id))
    .sort(byVersionDesc)
    .map((version) => {
      const manifest = JSON.parse(readFileSync(join(HERE, 'src', id, version, 'hew-plugin.json'), 'utf8'))
      const pkg = read(join('packages', `${id}-${version}.hewplugin`))
      return { version, manifest, pkg }
    })
}

/** The I21 authority summary of a manifest, read as the kernel reads it. */
function authorityOf(manifest) {
  const contributes = manifest.contributes ?? {}
  const commands = contributes.commands ?? []
  return {
    permissions: manifest.permissions ?? [],
    optionalPermissions: manifest.optionalPermissions ?? [],
    startup: (manifest.activation ?? []).includes('on_startup'),
    windows: Array.isArray(contributes.windows) && contributes.windows.length > 0,
    name: manifest.name,
    activationReason: null,
    commands: commands.map((c) => ({
      id: c.id,
      class: c.class,
      permission: c.permission ?? (c.class === 'read_only' ? 'model.read' : 'model.write'),
    })),
    contributes: Object.keys(contributes)
      .filter((k) => k !== 'commands' && (Array.isArray(contributes[k]) ? contributes[k].length > 0 : contributes[k] != null))
      .sort(),
  }
}

/** Splits `id@version`; a bare id has no version. */
function parseAt(text) {
  const at = text.indexOf('@')
  return at < 0 ? { id: text, version: null } : { id: text.slice(0, at), version: text.slice(at + 1) }
}

/**
 * The fixture's list and files for `base`. Options (all optional):
 * held, blocks ("id" or "id@ver"), dropSource (a source name), unlist (ids),
 * dropVersions ("id@ver"), wrongHash ("id@ver"). Version keys use the
 * plugin's own id (com.example.alpha), not its folder name.
 */
export function generate({ base = DEFAULT_BASE, held = [], blocks = [], dropSource = null, unlist = [], dropVersions = [], wrongHash = [], extra = [] } = {}) {
  const heldSet = new Set(held)
  const dropSet = new Set(dropVersions)
  const wrongSet = new Set(wrongHash)
  const files = new Map()
  const list = { hew: 1, built: BUILT, plugins: [], blocked: [] }

  for (const source of SOURCES) {
    const sourceUrl = `${base}/${source.name}/`
    const sourceRef = `web:${sourceUrl}hew.json`
    const indexPlugins = []
    const offered = [
      ...source.plugins.map((folder) => ({ folder, all: versionsOf(folder) })),
      ...extra
        .filter((e) => e.source === source.name)
        .map(({ manifest, pkg }) => ({ folder: manifest.id, all: [{ version: manifest.version, manifest, pkg }] })),
    ]
    for (const { folder, all } of offered) {
      const id = all[0].manifest.id
      const kept = all.filter((v) => !dropSet.has(`${id}@${v.version}`))
      if (kept.length === 0) continue
      const listed = dropSource !== source.name && !unlist.includes(id)
      const icon = folder === 'alpha' ? read(join('src', folder, all[0].version, 'icon.png')) : null
      const versions = []
      for (const v of kept) {
        const key = `${id}@${v.version}`
        const pkgPath = `packages/${folder}-${v.version}.hewplugin`
        const servedBytes = Buffer.from(v.pkg)
        if (wrongSet.has(key)) servedBytes[servedBytes.length >> 1] ^= 0x01
        files.set(`${sourceUrl}${pkgPath}`, { bytes: servedBytes, type: 'application/octet-stream' })
        const hash = sha256(v.pkg)
        indexPlugins.push({
          id,
          version: v.version,
          package: pkgPath,
          sha256: hash,
          bytes: v.pkg.length,
          hew: 1,
          ...(icon === null ? {} : { icon: 'icons/alpha.png' }),
        })
        const isHeld = heldSet.has(key)
        versions.push({
          version: v.version,
          package: pkgPath,
          sha256: hash,
          bytes: v.pkg.length,
          ...(v.manifest.hew === undefined ? {} : { hewRange: v.manifest.hew }),
          api: v.manifest.api,
          permissions: v.manifest.permissions ?? [],
          optionalPermissions: v.manifest.optionalPermissions ?? [],
          startup: (v.manifest.activation ?? []).includes('on_startup'),
          windows: authorityOf(v.manifest).windows,
          requires: v.manifest.requires ?? [],
          authority: authorityOf(v.manifest),
          status: isHeld ? 'held' : 'ok',
          ...(isHeld ? { heldFor: 'Held for the fixture: this version is not offered yet.' } : {}),
          seen: SEEN,
        })
      }
      if (icon !== null) files.set(`${sourceUrl}icons/alpha.png`, { bytes: icon, type: 'image/png' })
      const shown = all.find((v) => v.version === kept[0].version).manifest
      const highest = versions.find((v) => v.status !== 'held').version
      list.plugins.push({
        id,
        source: sourceRef,
        listed,
        name: shown.name,
        description: shown.description,
        author: AUTHOR,
        license: LICENSE,
        ...(icon === null ? {} : { icon: { path: 'icons/alpha.png', sha256: sha256(icon), bytes: icon.length } }),
        shop: (shown.contributes?.sheets ?? []).length > 0,
        highest,
        versions,
      })
    }
    if (dropSource !== source.name) {
      const index = {
        hew: 1,
        name: `Hew fixture plugins (${source.name})`,
        author: AUTHOR.name,
        license: LICENSE,
        items: [],
        plugins: indexPlugins,
      }
      files.set(`${sourceUrl}hew.json`, { bytes: Buffer.from(JSON.stringify(index, null, 2)), type: 'application/json' })
    }
  }

  for (const text of blocks) {
    const { id, version } = parseAt(text)
    list.blocked.push({
      id,
      ...(version === null ? {} : { version }),
      reason: 'A known fault in this build. Fixture block.',
      link: `${base}/why`,
    })
  }
  list.plugins.sort((a, b) => (a.id < b.id ? -1 : a.id > b.id ? 1 : 0))
  const listBytes = Buffer.from(JSON.stringify(list, null, 2))
  return { list, listBytes, files }
}

function main(argv) {
  const opt = { base: DEFAULT_BASE, held: [], blocks: [], dropSource: null, unlist: [], dropVersions: [], wrongHash: [], out: null }
  const repeat = { '--held': 'held', '--block': 'blocks', '--unlist': 'unlist', '--drop-version': 'dropVersions', '--wrong-hash': 'wrongHash' }
  for (let i = 0; i < argv.length; i++) {
    const flag = argv[i]
    const value = argv[++i]
    if (value === undefined) throw new Error(`${flag} needs a value`)
    if (flag === '--out') opt.out = value
    else if (flag === '--base') opt.base = value.replace(/\/+$/, '')
    else if (flag === '--drop-source') opt.dropSource = value
    else if (repeat[flag]) opt[repeat[flag]].push(value)
    else throw new Error(`unknown argument ${flag}`)
  }
  if (opt.out === null) throw new Error('--out <dir> is required')
  const { listBytes, files } = generate(opt)
  mkdirSync(opt.out, { recursive: true })
  writeFileSync(join(opt.out, 'plugin-list.json'), listBytes)
  for (const [url, { bytes }] of files) {
    const rel = url.slice(opt.base.length + 1)
    mkdirSync(dirname(join(opt.out, rel)), { recursive: true })
    writeFileSync(join(opt.out, rel), bytes)
  }
  console.log(`wrote plugin-list.json and ${files.size} source files to ${opt.out}`)
}

if (process.argv[1] === fileURLToPath(import.meta.url)) main(process.argv.slice(2))
