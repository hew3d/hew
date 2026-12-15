#!/usr/bin/env node
// The derived "now" version of a build that is not a tagged release
// (docs/design/dev-version.md D3 to D6, D9). The Rust twin is
// crates/build-version; both read the same vectors
// (crates/build-version/tests/vectors.json).
//
//   node scripts/dev-version.mjs [--preview]
//
// prints the derived version and exits 0, or prints why none can be derived
// on stderr and exits 1 (the pipeline relies on that exit under `set -e`).

import { spawnSync } from 'node:child_process'
import { realpathSync } from 'node:fs'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'

const HERE = dirname(fileURLToPath(import.meta.url))
const REPO_ROOT = resolve(HERE, '..')

// D5 grammar pieces. Numbers take no leading zeros; the SHA is eight or more
// lowercase hex digits, as git prints it.
const NUM = '(?:0|[1-9]\\d*)'
const CORE = `${NUM}\\.${NUM}\\.${NUM}`
const SHA = '[0-9a-f]{8,}'
// The label of release.yml: one identifier, no dots.
const LABEL = '(?:0|[1-9][0-9]*|[0-9]*[A-Za-z-][0-9A-Za-z-]*)'
const U64_MAX = 18446744073709551615n

/** Whether every number of a dotted core fits a u64 (the Rust side parses u64). */
function fitsU64(core) {
  return core.split('.').every((n) => BigInt(n) <= U64_MAX)
}

/** Parses the tag of a `git describe` output: `<tag>-<N>-g<sha>`, read from
 *  the right so that a pre-release label may hold hyphens. */
const DESCRIBE_RE = new RegExp(`^(.+)-([0-9]+)-g(${SHA})$`)
/** The release tag pattern of release.yml, `v[0-9]*` without a hyphen. */
const RELEASE_TAG_RE = new RegExp(`^v(${CORE})$`)
/** The pre-release tag pattern, `v[0-9]*-pre.*`, with a valid label. */
const PRE_TAG_RE = new RegExp(`^v(${CORE})-pre\\.(${LABEL})$`)

/** The four forms of D5, used to check a version that came from the environment. */
const DERIVED_RE = new RegExp(
  `^(?:${CORE}` +
    `|${NUM}\\.${NUM}\\.0-dev\\.[1-9]\\d*\\.g${SHA}` +
    `|${CORE}-pre\\.${LABEL}` +
    `|${CORE}-pre\\.${LABEL}\\.dev\\.[1-9]\\d*\\.g${SHA})$`,
)

/** Whether `v` has one of the four derived forms of D5 with valid numbers and label. */
export function isDerivedVersion(v) {
  if (!DERIVED_RE.test(v)) return false
  const core = v.match(/^\d+\.\d+\.\d+/)
  return core !== null && fitsU64(core[0])
}

/** Splits `<tag>-<N>-g<sha>` into its parts, or null when the shape is wrong. */
function parseDescribe(out) {
  const m = DESCRIBE_RE.exec(out)
  if (!m) return null
  return { tag: m[1], distance: Number(m[2]), sha: m[3] }
}

/** The candidate of one input by D5, or null when its tag does not match. */
function candidate(out, preRelease) {
  const d = parseDescribe(out)
  if (!d) return null
  if (preRelease) {
    const m = PRE_TAG_RE.exec(d.tag)
    if (!m || !fitsU64(m[1])) return null
    const [, core, label] = m
    if (d.distance === 0) return `${core}-pre.${label}`
    return `${core}-pre.${label}.dev.${d.distance}.g${d.sha}`
  }
  const m = RELEASE_TAG_RE.exec(d.tag)
  if (!m || !fitsU64(m[1])) return null
  const core = m[1]
  if (d.distance === 0) return core
  const [major, minor] = core.split('.')
  const next = BigInt(minor) + 1n
  if (next > U64_MAX) return null
  return `${major}.${next}.0-dev.${d.distance}.g${d.sha}`
}

/** Semver precedence between two derived versions (both valid). */
function compareSemver(a, b) {
  const split = (v) => {
    const i = v.indexOf('-')
    const core = (i < 0 ? v : v.slice(0, i)).split('.').map(Number)
    const pre = i < 0 ? [] : v.slice(i + 1).split('.')
    return { core, pre }
  }
  const x = split(a)
  const y = split(b)
  for (let i = 0; i < 3; i++) if (x.core[i] !== y.core[i]) return x.core[i] < y.core[i] ? -1 : 1
  if (x.pre.length === 0 || y.pre.length === 0) return y.pre.length - x.pre.length
  for (let i = 0; i < Math.min(x.pre.length, y.pre.length); i++) {
    const p = x.pre[i]
    const q = y.pre[i]
    const pn = /^\d+$/.test(p)
    const qn = /^\d+$/.test(q)
    if (pn && qn) {
      if (Number(p) !== Number(q)) return Number(p) < Number(q) ? -1 : 1
    } else if (pn !== qn) {
      return pn ? -1 : 1
    } else if (p !== q) {
      return p < q ? -1 : 1
    }
  }
  return x.pre.length === y.pre.length ? 0 : x.pre.length < y.pre.length ? -1 : 1
}

/**
 * @param {{ preview: boolean, pre: string | null, release: string | null }} inputs
 *   `pre` and `release` are the raw `git describe` outputs.
 * @returns {string | null}
 */
export function deriveVersion({ preview, pre, release }) {
  const fromRelease = release == null ? null : candidate(release, false)
  if (!preview) return fromRelease
  const fromPre = pre == null ? null : candidate(pre, true)
  if (fromPre === null) return fromRelease
  if (fromRelease === null) return fromPre
  return compareSemver(fromPre, fromRelease) >= 0 ? fromPre : fromRelease
}

function clearedGitEnv() {
  const env = { ...process.env }
  delete env.GIT_DIR
  delete env.GIT_WORK_TREE
  delete env.GIT_INDEX_FILE
  return env
}

/** Runs git at the repository root. Returns trimmed stdout, or null when git
 *  is missing or the command fails. `missing` records that git is absent. */
function git(args, state) {
  const r = spawnSync('git', args, {
    cwd: REPO_ROOT,
    encoding: 'utf8',
    env: clearedGitEnv(),
    stdio: ['ignore', 'pipe', 'ignore'],
  })
  if (r.error) {
    state.missing = true
    return null
  }
  if (r.status !== 0) return null
  return r.stdout.replace(/^[\r\n]+|[\r\n]+$/g, '')
}

/** The derived version, or the reason there is none (D6). */
export function inspectDerived({ preview }) {
  const state = { missing: false }
  const fail = (reason) => ({ version: null, reason })
  const top = git(['rev-parse', '--show-toplevel'], state)
  if (state.missing) return fail('git is not installed, so the build keeps the file version.')
  if (top === null) return fail('this directory is not a git checkout, so the build keeps the file version.')
  let rootReal
  let topReal
  try {
    rootReal = realpathSync(REPO_ROOT)
    topReal = realpathSync(top)
  } catch {
    return fail('cannot resolve the repository root, so the build keeps the file version.')
  }
  if (topReal !== rootReal) {
    return fail('this source tree is not the top of its own git repository (it is inside another one), so the build keeps the file version.')
  }
  const shallow = git(['rev-parse', '--is-shallow-repository'], state)
  if (shallow === 'true') {
    return fail(
      'this clone is shallow, so its tags and distances are wrong. Fetch the full history (git fetch --unshallow) or use a full clone.',
    )
  }
  const release = git(
    ['describe', '--tags', '--long', '--abbrev=8', '--match', 'v[0-9]*', '--exclude', '*-*'],
    state,
  )
  const pre = preview
    ? git(['describe', '--tags', '--long', '--abbrev=8', '--match', 'v[0-9]*-pre.*'], state)
    : null
  const version = deriveVersion({ preview, pre, release })
  if (version !== null) return { version, reason: null }
  if (release === null && pre === null) {
    return fail('no release or pre-release tag is reachable from this commit, so the build keeps the file version.')
  }
  return fail('the tags reachable from this commit do not give a version for this build, so the build keeps the file version.')
}

/**
 * @param {{ preview: boolean }} options
 * @returns {string | null} the derived version, or null when none can be derived.
 */
export function readDerivedVersion({ preview }) {
  return inspectDerived({ preview }).version
}

function main(argv) {
  let preview = false
  for (const arg of argv) {
    if (arg === '--preview') preview = true
    else {
      console.error('usage: node scripts/dev-version.mjs [--preview]')
      process.exit(2)
    }
  }
  const { version, reason } = inspectDerived({ preview })
  if (version === null) {
    console.error(`dev-version: ${reason}`)
    process.exit(1)
  }
  console.log(version)
}

// Run as the CLI when argv[1] names this file. Both sides are resolved to
// real paths, so an absolute or symlinked invocation also runs main().
function isMain() {
  if (!process.argv[1]) return false
  try {
    return realpathSync(process.argv[1]) === realpathSync(fileURLToPath(import.meta.url))
  } catch {
    return false
  }
}

if (isMain()) main(process.argv.slice(2))
