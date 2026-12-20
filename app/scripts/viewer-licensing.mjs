// The licensing text the model viewer's bundle carries, made while it is built
// (vite.viewer.config.ts; docs/design/model-viewer.md D40): the comment at
// the top of hew-viewer.js and hew-viewer-skp.js, and THIRD-PARTY-NOTICES.txt
// for the other people's code in the two scripts and the two wasm modules.
//
// The notices cover what is really in the two files: the npm packages in the
// first script's module graph, and the crates `cargo tree` links into the
// viewer kernel, with its `skp` feature, for wasm32 (normal dependencies
// only; build scripts, dev dependencies and procedural macros do not ship).
// The `skp` feature's tree is a superset of the plain build's, so one list
// covers both modules (docs/design/skpwright-site-support.md D14).
// License texts are read
// from each package's own directory. Anything with no text there, and no
// SPDX expression whose standard text is held here, fails the build.

import { spawnSync } from 'node:child_process'
import { existsSync, readFileSync, readdirSync, statSync } from 'node:fs'
import { dirname, join, sep } from 'node:path'
import { fileURLToPath } from 'node:url'

const REPO_ROOT = dirname(dirname(dirname(fileURLToPath(import.meta.url))))
const CRATE = 'wasm-viewer'
const SOURCE_URL = 'https://github.com/hew3d/hew'
const COPYRIGHT = 'Copyright (C) 2026 Kurt Granroth'
export const LICENSE_NAME = 'AGPL-3.0-only with the Hew Plugin API Exception'
export const NOTICES_FILE = 'THIRD-PARTY-NOTICES.txt'

/** A license, copying or notice file at the top of a package. */
const LICENSE_FILE = /^(licen[cs]e|copying|copyright|notice|unlicense)([-._].*)?$/i

function run(command, args) {
  const result = spawnSync(command, args, { cwd: REPO_ROOT, encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 })
  if (result.status !== 0) {
    throw new Error(`${command} ${args.join(' ')} failed: ${result.error?.message ?? result.stderr}`)
  }
  return result.stdout
}

// ------------------------------------------------------------------ banner

/**
 * Which source this build is of. A release is a GitHub Actions run on a tag
 * (the workflow sets nothing for this: Actions does); any other build,
 * scripts/stage-local-release.sh's included, is named by its commit.
 */
export function sourceVersion(env = process.env) {
  if (env.GITHUB_REF_TYPE === 'tag' && /^v\d/.test(env.GITHUB_REF_NAME ?? '')) {
    return { title: env.GITHUB_REF_NAME, ref: env.GITHUB_REF_NAME, release: true, modified: false }
  }
  const version = /^version = "(.+)"$/m.exec(readFileSync(join(REPO_ROOT, 'Cargo.toml'), 'utf8'))?.[1]
  const commit = run('git', ['rev-parse', 'HEAD']).trim()
  const modified = run('git', ['status', '--porcelain', '--untracked-files=no']).trim() !== ''
  return {
    title: `${version}, development build of commit ${commit.slice(0, 12)}`,
    ref: commit,
    release: false,
    modified,
  }
}

/** The comment at the top of hew-viewer.js and of hew-viewer-skp.js. `/*!`
 *  marks it as one to keep. */
export function banner(source = sourceVersion()) {
  return [
    '/*!',
    ` * Hew viewer ${source.title}`,
    ` * ${COPYRIGHT}`,
    ` * License: ${LICENSE_NAME}`,
    ' * This notice covers hew-viewer.js, hew-viewer.wasm, hew-viewer-skp.js and',
    ' * hew-viewer-skp.wasm. hew-viewer-skp.wasm includes Skpwright, under',
    ' * GPL-3.0-only (its text is in THIRD-PARTY-NOTICES.txt).',
    ` * Source code of this exact version: ${SOURCE_URL}/tree/${source.ref}`,
    ...(source.modified ? [' * Built with local changes that are not in that commit.'] : []),
    ` * See LICENSE, LICENSE-EXCEPTION and ${NOTICES_FILE} beside this file.`,
    ' */',
  ].join('\n')
}

// -------------------------------------------------------------- components

function licenseTexts(dir) {
  return readdirSync(dir)
    .filter((name) => LICENSE_FILE.test(name) && statSync(join(dir, name)).isFile())
    .sort()
    .map((name) => ({ file: name, text: readFileSync(join(dir, name), 'utf8') }))
}

/** The crates linked into the viewer's wasm module, Hew's own left out. */
export function viewerCrates() {
  const tree = run('cargo', [
    'tree', '--locked', '-p', CRATE, '--features', 'skp', '--target', 'wasm32-unknown-unknown',
    '-e', 'normal,no-proc-macro', '--prefix', 'none', '-f', '{p}',
  ])
  const metadata = JSON.parse(run('cargo', ['metadata', '--locked', '--format-version', '1']))
  const packages = new Map(metadata.packages.map((p) => [`${p.name} ${p.version}`, p]))
  const own = new Set(metadata.workspace_members)
  const found = new Map()
  for (const line of tree.split('\n')) {
    if (line.trim() === '') continue
    const [name, version] = line.trim().split(' ')
    const key = `${name} ${version.replace(/^v/, '')}`
    const pkg = packages.get(key)
    if (pkg === undefined) throw new Error(`cargo metadata does not know the linked crate ${key}`)
    if (own.has(pkg.id)) continue
    const dir = dirname(pkg.manifest_path)
    const texts = licenseTexts(dir)
    if (pkg.license_file && !texts.some((t) => t.file === pkg.license_file)) {
      texts.push({ file: pkg.license_file, text: readFileSync(join(dir, pkg.license_file), 'utf8') })
    }
    found.set(key, { kind: 'crate', name, version: pkg.version, spdx: pkg.license ?? null, texts })
  }
  if (found.size === 0) throw new Error(`cargo tree listed no third-party crate for ${CRATE}`)
  return [...found.values()]
}

/** The npm packages whose modules are among `moduleIds`, the script's module
 *  graph. A module that is neither a package's nor the app's own fails the
 *  build: someone's code would ship unnamed. */
export function bundledPackages(moduleIds) {
  const appSource = join(REPO_ROOT, 'app', 'src') + sep
  const found = new Map()
  for (const id of moduleIds) {
    const file = id.split('?')[0].split('/').join(sep)
    const marker = `${sep}node_modules${sep}`
    const at = file.lastIndexOf(marker)
    if (at === -1) {
      if (file.startsWith(appSource)) continue
      throw new Error(`the viewer bundle holds a module of unknown origin, so its license is unknown: ${JSON.stringify(id)}`)
    }
    const parts = file.slice(at + marker.length).split(sep)
    const folder = parts.slice(0, parts[0].startsWith('@') ? 2 : 1)
    const dir = join(file.slice(0, at), 'node_modules', ...folder)
    if (found.has(dir)) continue
    if (!existsSync(join(dir, 'package.json'))) throw new Error(`no package.json for the bundled module ${id}`)
    const manifest = JSON.parse(readFileSync(join(dir, 'package.json'), 'utf8'))
    found.set(dir, {
      kind: 'npm package',
      name: manifest.name,
      version: manifest.version,
      spdx: typeof manifest.license === 'string' ? manifest.license : null,
      texts: licenseTexts(dir),
    })
  }
  return [...found.values()]
}

// ---------------------------------------------------------- standard texts

const MIT = `MIT License

Copyright (c) the authors of the work named above

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
`

/** SPDX id to its standard text. Apache's is read from the copy in the tree. */
const STANDARD = {
  MIT: () => MIT,
  'Apache-2.0': () => readFileSync(join(REPO_ROOT, 'crates/vendor/dae-parser/LICENSE-APACHE'), 'utf8'),
}

/** The license ids whose standard texts satisfy `expression`: every side of
 *  an AND, one side of an OR. Null when the texts held here cannot. */
export function standardIdsFor(expression) {
  // Cargo's older "A/B" means "A OR B".
  const tokens = expression.replaceAll('/', ' OR ').match(/\(|\)|[^\s()]+/g) ?? []
  let at = 0
  const alternation = () => {
    let result = conjunction()
    while (tokens[at] === 'OR') {
      at += 1
      const other = conjunction()
      result ??= other
    }
    return result
  }
  const conjunction = () => {
    let result = term()
    while (tokens[at] === 'AND') {
      at += 1
      const other = term()
      result = result === null || other === null ? null : [...result, ...other]
    }
    return result
  }
  const term = () => {
    const token = tokens[at++]
    if (token === '(') {
      const inner = alternation()
      at += 1
      return inner
    }
    // An exception changes the terms, and its text is not held here.
    if (tokens[at] === 'WITH') {
      at += 2
      return null
    }
    return Object.hasOwn(STANDARD, token) ? [token] : null
  }
  const result = alternation()
  return at === tokens.length ? result : null
}

// ----------------------------------------------------------------- notices

// The standard library is linked into every Rust wasm module, and is in no
// cargo listing.
const RUST_STD = {
  kind: 'toolchain',
  name: 'The Rust standard library and its dependencies',
  version: null,
  spdx: 'MIT OR Apache-2.0',
  texts: [],
}

const label = (c) => (c.version === null ? c.name : `${c.name} ${c.version} (${c.kind})`)
const normalize = (text) => `${text.replace(/\r\n?/g, '\n').replace(/[ \t]+$/gm, '').trim()}\n`

/** THIRD-PARTY-NOTICES.txt for these components. Identical license texts are
 *  printed once, under everything they cover.
 *  @throws naming every component that has no license text and no usable SPDX
 *  expression. */
export function formatNotices(components) {
  const sorted = [...components].sort((a, b) => label(a).localeCompare(label(b), 'en'))
  const texts = new Map()
  const unlicensed = []
  const fallbacks = []
  const index = []
  const add = (component, file, text) => {
    const key = normalize(text)
    if (!texts.has(key)) texts.set(key, [])
    texts.get(key).push(`${label(component)}: ${file}`)
  }
  for (const component of sorted) {
    if (component.texts.length > 0) {
      for (const { file, text } of component.texts) add(component, file, text)
    } else {
      const ids = component.spdx === null ? null : standardIdsFor(component.spdx)
      if (ids === null) {
        unlicensed.push(`${label(component)} (license: ${component.spdx ?? 'none declared'})`)
        continue
      }
      for (const id of ids) add(component, `standard ${id} text`, STANDARD[id]())
      if (component !== RUST_STD) fallbacks.push(`${label(component)}: ${ids.join(' and ')}`)
    }
    index.push(`  ${label(component)}: ${component.spdx ?? 'see its license text'}`)
  }
  if (unlicensed.length > 0) {
    throw new Error(`no license text, and no SPDX expression with a standard text, for:\n  ${unlicensed.join('\n  ')}`)
  }
  const rule = '-'.repeat(72)
  const sections = [...texts].map(([text, covers]) => `${rule}\n${covers.join('\n')}\n${rule}\n\n${text}`)
  return {
    fallbacks,
    text: [
      'Third-party notices for the Hew viewer',
      '',
      'hew-viewer.js, hew-viewer.wasm, hew-viewer-skp.js and hew-viewer-skp.wasm',
      'contain the work of others, listed',
      'below with its licenses. Where a work offers a choice of licenses, any',
      'one of them may be used. Hew itself is covered by LICENSE and',
      'LICENSE-EXCEPTION.',
      '',
      ...index,
      '',
      ...sections,
    ].join('\n'),
  }
}

/** The notices file for a script whose module graph is `moduleIds`. */
export function thirdPartyNotices(moduleIds) {
  const packages = bundledPackages(moduleIds)
  if (packages.length === 0) throw new Error('the viewer bundle names no npm package: the module graph was not read')
  return formatNotices([...packages, ...viewerCrates(), RUST_STD])
}
