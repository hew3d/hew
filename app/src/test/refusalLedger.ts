/**
 * The refusal ledger: the universe of refusal names, `corpus/refusals/
 * LEDGER.tsv`, `BUDGET.tsv` and the gate over them (DEVELOPMENT.md, the
 * Guiding Light). Test-only code: the app never imports it.
 *
 * The specs are `app/src/refusalLedger.test.ts`.
 */

import { readFileSync, readdirSync } from 'node:fs'
import { resolve } from 'node:path'
import { WRAPPER_CODES } from '../kernelErrors'
import {
  APP_ERROR_CODES,
  KERNEL_LEAF_ENUMS,
  docErrBody,
  enumItems,
  extractDocErrDelegators,
  extractEnumVariants,
  findBlock,
  matchingBracket,
  productionRust,
  scan,
  splitTopLevel,
} from './sourceScan'

export const LEDGER_PATH = 'corpus/refusals/LEDGER.tsv'
export const BUDGET_PATH = 'corpus/refusals/BUDGET.tsv'
/**
 * The registry's refusal names, written from `Registry::reference()` by
 * `crates/api/tests/generate_artifacts.rs` (regenerated and pinned the way
 * the other API artifacts are). One name per line, sorted, each once; lines
 * starting with `#` are comments.
 */
export const REGISTRY_NAMES_PATH = 'corpus/refusals/REGISTRY.gen.txt'

/** The classes, worst first. */
export const CLASSES = [
  'unreviewed',
  'unbuilt',
  'late',
  'justified',
  'prevented',
  'internal',
  'environment',
  'api-only',
] as const
export type RefusalClass = (typeof CLASSES)[number]

/** The classes that are open defects. */
export const OPEN_CLASSES: readonly RefusalClass[] = ['unreviewed', 'unbuilt', 'late', 'justified']

export const AREAS = ['curves', 'solids', 'sketch', 'document', 'io', 'library', 'plugin', 'api'] as const

/** What follows the last `:` of one entry of the `surfaces` column. */
export const SURFACE_SUFFIXES = [
  'toast',
  'status',
  'hover',
  'red',
  'blocked',
  'disabled',
  'disabled+why',
  'silent',
] as const

/**
 * `LEDGER.tsv`'s header row, tab-separated, in this order. Lines starting
 * with `#` are comments; one trailing newline is allowed.
 */
export const LEDGER_COLUMNS = [
  'name',
  'origin',
  'area',
  'class',
  'surfaces',
  'adapts',
  'sub_tolerance',
  'tolerance',
  'cites',
  'reopens',
  'proof',
  'note',
] as const
export type LedgerColumn = (typeof LEDGER_COLUMNS)[number]
export type LedgerRow = Record<LedgerColumn, string>

/**
 * `BUDGET.tsv`'s header row; then one row per class, eight in all. Comments
 * and the trailing newline as in the ledger.
 */
export const BUDGET_COLUMNS = ['class', 'count'] as const

/**
 * One place a refusal name comes into being. `origin` is `Enum::Variant`,
 * `wasm-api:CODE`, `api`, `app:Code`, `plugin` or `wrapper`.
 */
export interface Mint {
  code: string
  origin: string
  /** The key it is counted under when not `ledgerKey(code)`: a folded PluginError name. */
  key?: string
}

export interface UniverseEntry {
  /** The wire name: the ledger row's `name`. */
  key: string
  /** Every spelling that shares the key, sorted, each once. */
  codes: readonly string[]
  /** Every origin that mints it, sorted, each once. */
  origins: readonly string[]
}

/** Keyed by `UniverseEntry.key`. */
export type Universe = ReadonlyMap<string, UniverseEntry>

export type ViolationRule =
  /** Case 1: a universe name with no ledger row. */
  | 'missing-row'
  /** Case 2: a ledger row whose name is not in the universe. */
  | 'orphan-row'
  /** Case 3: a class outside the eight. */
  | 'bad-class'
  /** Case 4: a `justified` row whose proof is not an existing file in the repository. */
  | 'missing-proof'
  /** Case 5. */
  | 'over-budget'
  /** Case 6. */
  | 'under-budget'
  /** Case 7: a column value outside its allowed set. */
  | 'bad-value'
  /** Case 8. */
  | 'surface-class'
  | 'duplicate-key'
  /** Rows not in ascending code-unit order of `name`. */
  | 'unsorted'
  /** A file whose shape is wrong: header, cell count, budget rows. */
  | 'format'

export interface Violation {
  rule: ViolationRule
  /** The ledger key the violation is about; the class for a budget count. */
  name?: string
  message: string
}

export interface GateInput {
  universe: Universe
  ledgerText: string
  budgetText: string
  /** The constant names `crates/kernel/src/tol.rs` declares. */
  tolConstants: ReadonlySet<string>
  /**
   * Whether a repository-relative path exists. The gate first holds a
   * `justified` row's proof to a file path inside the repository.
   */
  proofExists: (path: string) => boolean
}

/**
 * The enums the universe reads variants from: those whose variants have copy,
 * and those whose codes reach the boundary without it. This list is wider
 * than the one `kernelErrors.test.ts` holds to the copy table.
 */
const SCRAPED_ENUMS: typeof KERNEL_LEAF_ENUMS = [
  ...KERNEL_LEAF_ENUMS,
  ['AxesFrameError', 'crates/kernel/src/axes.rs'],
  ['OffsetError', 'crates/kernel/src/offset.rs'],
  ['TessellateError', 'crates/tessellate/src/lib.rs'],
]

/**
 * Kernel errors a person meets without a boundary code: the ingest builds an
 * import mesh by mesh and reports a mesh it could not build in the import
 * report, with the error's message as the reason. Only the variants named
 * here are universe names. This is not a scrape of the enum, so it does not
 * count as one for `findUnscrapedDelegations`.
 */
const REPORTED_SKIPS: ReadonlyArray<readonly [name: string, path: string, variants: readonly string[]]> = [
  ['TopologyError', 'crates/kernel/src/error.rs', ['NonPlanarFace']],
]

/**
 * Whether a proof's path names a file inside the repository: relative (no
 * leading `/`, drive letter or backslash), with no empty, `.` or `..`
 * segment, so it cannot climb out, and ending in a file name with an
 * extension, so a directory that exists does not pass for one.
 */
function isProofPath(path: string): boolean {
  if (path.startsWith('/') || path.includes('\\') || /^[A-Za-z]:/.test(path)) return false
  const segments = path.split('/')
  if (segments.some((s) => s === '' || s === '.' || s === '..')) return false
  return /^[^.].*\.[A-Za-z0-9]+$/.test(segments[segments.length - 1])
}

const ORIGIN = /^(?:[A-Za-z]\w*::[A-Za-z]\w*|(?:wasm-api|app):[A-Za-z]\w*|api|plugin|wrapper)$/
/** One entry of the `surfaces` column: a name, then the suffix. */
const SURFACE = /^[^:].*:([^:]*)$/

const sorted = (values: Iterable<string>): string[] => [...new Set(values)].sort()

/** Every first capture group of `pattern` (which must be global) in `text`. */
const captures = (text: string, pattern: RegExp): string[] => [...text.matchAll(pattern)].map((m) => m[1])

/**
 * The ledger key of a code: a Pascal-case code (a leading capital, no
 * underscore, some lowercase letter) in the snake_case
 * `crates/api/src/refusal.rs` `snake_case` produces; any other code
 * lowercased with its underscores kept.
 */
export function ledgerKey(code: string): string {
  const pascal = /^[A-Z]/.test(code) && !code.includes('_') && /[a-z]/.test(code)
  if (!pascal) return code.toLowerCase()
  return code.replace(/[A-Z]/g, (c, at: number) => (at > 0 ? '_' : '') + c.toLowerCase())
}

/** Groups mints by key. */
export function buildUniverse(mints: readonly Mint[]): Universe {
  const byKey = new Map<string, Mint[]>()
  for (const mint of mints) {
    const key = mint.key ?? ledgerKey(mint.code)
    const group = byKey.get(key)
    if (group === undefined) byKey.set(key, [mint])
    else group.push(mint)
  }
  return new Map(
    sorted(byKey.keys()).map((key) => {
      const group = byKey.get(key) as Mint[]
      return [key, { key, codes: sorted(group.map((m) => m.code)), origins: sorted(group.map((m) => m.origin)) }]
    }),
  )
}

/**
 * Every literal code one `crates/wasm-api/src/*.rs` source mints:
 * `ApiError("CODE: …")`, `ApiError(format!("CODE: …"))`,
 * `ApiError::new("CODE", …)`, `stale("CODE", …)`, `JsError::new("CODE: …")`,
 * `JsError::new(&format!("CODE: …"))` and `error_answer("CODE", …)`. Comments
 * and computed codes contribute nothing.
 */
export function extractWasmCodes(source: string): string[] {
  const { code } = productionRust(source)
  const name = '([A-Za-z][A-Za-z0-9_]*)'
  return [
    // `ApiError("CODE: …")` and `JsError::new("CODE: …")`, formatted or not.
    ...captures(code, new RegExp(`\\b(?:ApiError|JsError::new)\\(\\s*(?:&\\s*)?(?:format!\\(\\s*)?"${name}:`, 'g')),
    // Constructors whose first argument is the bare code.
    ...captures(code, new RegExp(`\\b(?:ApiError::new|stale|error_answer)\\(\\s*"${name}"`, 'g')),
  ]
}

/**
 * The names one Rust source passes to `Refusal::api`: string literals, and
 * `const` names declared as a string literal in the same source. Computed
 * names contribute nothing.
 */
export function extractRefusalApiNames(source: string): string[] {
  const { code } = productionRust(source)
  const constants = new Map(
    [...code.matchAll(/\bconst\s+([A-Z][A-Z0-9_]*)\s*:\s*&(?:'static\s+)?str\s*=\s*"([^"]*)"/g)].map((m) => [m[1], m[2]]),
  )
  const names: string[] = []
  for (const m of code.matchAll(/\bRefusal::api\(\s*(?:"([A-Za-z][A-Za-z0-9_]*)"|(?:\w+::)*([A-Z][A-Z0-9_]*)\b)/g)) {
    const name = m[1] ?? constants.get(m[2])
    if (name !== undefined) names.push(name)
  }
  return names
}

/**
 * The string literals the arms of `impl <type> { fn name(&self) … }` return
 * in one Rust source. Throws, naming the type, when the method is not found.
 */
function nameArms(source: string, type: string): string[] {
  const { code, mask } = scan(source, 'rust')
  const block = findBlock(mask, new RegExp(`\\bimpl ${type}\\s*\\{`))
  const inner = block && findBlock(mask.slice(block.start, block.end), /\bfn name\(&self\)[^{]*\{/)
  if (block === null || inner === null) throw new Error(`${type}::name not found — has it been renamed or moved?`)
  return captures(code.slice(block.start + inner.start, block.start + inner.end), /=>\s*"([a-z][a-z0-9_]*)"/g)
}

/**
 * The names the arms of `impl ExportError { fn name … }` return in
 * `crates/mesh-export/src/lib.rs`, origin `api`.
 */
export function extractExportErrorNames(source: string): string[] {
  return nameArms(source, 'ExportError')
}

/**
 * The codes one app TypeScript source mints: `new Error('Code: …')` (any
 * quote; thrown, returned, assigned or passed on) and `fail('code', …)`.
 * `SceneRenderer: …` names the throwing class and is not a code.
 * Also the literal name of a `new PluginError('name', …)`, on one line or
 * across lines (`extractPluginErrorNames`); a name passed as a variable
 * contributes nothing. `collectUniverse` reads no mock
 * (`tools/*Mock.ts`); the unions that reach the Library UI
 * (`RemoteFetchCode`, `SourceErrorCode`) are read by `extractUnionCodes`,
 * origin `app:<code>`.
 */
export function extractAppCodes(source: string): string[] {
  return [...plainAppCodes(source), ...extractPluginErrorNames(source)]
}

/** `extractAppCodes` without the PluginError names. */
function plainAppCodes(source: string): string[] {
  const { code } = scan(source, 'ts')
  return [
    ...captures(code, /\bnew Error\(\s*['"`]([A-Z][A-Za-z0-9_]*):/g).filter((c) => c !== 'SceneRenderer'),
    ...captures(code, /\bfail\(\s*['"]([A-Za-z][A-Za-z0-9_]*)['"]\s*[,)]/g),
  ]
}

/** The literal names of `new PluginError('name', …)` in one app source. */
export function extractPluginErrorNames(source: string): string[] {
  return captures(scan(source, 'ts').code, /\bnew PluginError\(\s*['"]([a-z][a-z0-9_]*)['"]/g)
}

/**
 * The names the plugin code answers when it cannot read one: `unknown`, what
 * `toPluginError` (`pluginError.ts`) makes of a message with no
 * `name:` prefix, and `storage_unavailable`, what the host's storage calls
 * (`refusalName` in the host core) answer a plugin when the store's
 * refusal has no usable name. The second is chosen in a conditional, which
 * no reader sees; both are listed so neither leaves the universe unseen.
 */
export const PLUGIN_FALLBACK_NAMES = ['storage_unavailable', 'unknown'] as const

/**
 * The key a PluginError name folds into: its `install_` twin, else its
 * `manifest_` twin, when that key is already in `keys`. The app strips the
 * prefix the kernel sends (`toPluginError`), so the bare name and the
 * prefixed one are one refusal. A name with no twin keeps its own key.
 */
export function pluginErrorKey(name: string, keys: ReadonlySet<string>): string {
  return [`install_${name}`, `manifest_${name}`].find((k) => keys.has(k)) ?? ledgerKey(name)
}

/**
 * Every literal code one `shells/tauri/src-tauri/src/**\/*.rs` source mints,
 * with its origin.
 *
 * Origin `api` (refusals the shell answers an API caller):
 * `BusRefusal::new("code", …)`, `Refused::new("code", …)`, the `name` of a
 * `Refused { … }` literal (a string, or the strings its `match` arms yield),
 * the strings the arms of a `let name = match …` yield ahead of a
 * `BusRefusal` or a `Refused` (which may take the name by shorthand), the
 * strings the arms of a `fn …_refusal_name(…) -> &'static str` yield, and
 * `OpError`'s `refusal` (the field, and the fallback when the window names
 * none).
 *
 * Origin `app:<code>` (refusals the shell hands the app's own UI): the
 * `refusal("code", …)` command-string helper and the `refusal: "code"` of a
 * `WatchEvent::Problem`.
 *
 * Plain strings with no code, the `"command_name: detail"` messages of
 * commands among them, comments, computed names and the `#[cfg(test)]` test
 * module contribute nothing.
 */
export function extractShellCodes(source: string): Mint[] {
  const { code, mask } = productionRust(source)
  const mints: Mint[] = []
  const api = (name: string): void => void mints.push({ code: name, origin: 'api' })
  const app = (name: string): void => void mints.push({ code: name, origin: `app:${name}` })
  const name = '"([A-Za-z][A-Za-z0-9_]*)"'
  const armStrings = (from: number, to: number): string[] =>
    captures(code.slice(from, to), new RegExp(`=>\\s*${name}`, 'g'))

  captures(code, new RegExp(`\\b(?:BusRefusal|Refused)::new\\(\\s*${name}`, 'g')).forEach(api)
  captures(code, new RegExp(`(?<![A-Za-z0-9_])refusal\\(\\s*${name}`, 'g')).forEach(app)

  /** The `{ … }` of every struct literal of `type` (not its declaration). */
  const literals = (type: string): { start: number; end: number }[] =>
    [...mask.matchAll(new RegExp(`\\b${type}\\s*\\{`, 'g'))]
      .filter((m) => !/(?:->|\bstruct|\bimpl|\bfor)\s*$/.test(mask.slice(0, m.index)))
      .map((m) => {
        const open = m.index + m[0].length - 1
        return { start: open + 1, end: matchingBracket(mask, open) }
      })
  /** The value of `field` in a struct literal, up to its top-level comma. */
  const fieldValue = (literal: { start: number; end: number }, field: string): { start: number; end: number } | null => {
    let from = literal.start
    for (const part of splitTopLevel(mask.slice(literal.start, literal.end))) {
      const m = new RegExp(`^\\s*${field}\\s*:\\s*`).exec(part)
      if (m !== null) return { start: from + m[0].length, end: from + part.length }
      from += part.length + 1
    }
    return null
  }

  for (const literal of literals('Refused')) {
    const value = fieldValue(literal, 'name')
    if (value === null) continue
    const text = code.slice(value.start, value.end).trim()
    const plain = new RegExp(`^${name}$`).exec(text)
    if (plain !== null) api(plain[1])
    else if (text.startsWith('match')) armStrings(value.start, value.end).forEach(api)
  }
  for (const literal of literals('OpError')) {
    const value = fieldValue(literal, 'refusal')
    if (value === null) continue
    captures(code.slice(value.start, value.end), new RegExp(`(?:^|unwrap_or\\()\\s*${name}`, 'g')).forEach(api)
  }
  for (const literal of literals('WatchEvent::Problem')) {
    const value = fieldValue(literal, 'refusal')
    if (value === null) continue
    const plain = new RegExp(`^${name}$`).exec(code.slice(value.start, value.end).trim())
    if (plain !== null) app(plain[1])
  }
  for (const m of mask.matchAll(/\blet name = match\b[^{;]*\{/g)) {
    const open = m.index + m[0].length - 1
    const end = matchingBracket(mask, open)
    // Up to the brace that closes the block holding the `let`.
    let depth = 0
    let after = end + 1
    while (after < mask.length && depth >= 0) {
      if (mask[after] === '{') depth++
      else if (mask[after] === '}') depth--
      after++
    }
    if (/\b(?:BusRefusal|Refused)\b/.test(mask.slice(open, after))) armStrings(open + 1, end).forEach(api)
  }
  for (const m of mask.matchAll(/\bfn \w+_refusal_name\b[^{;]*->\s*&'static str\s*\{/g)) {
    const open = m.index + m[0].length - 1
    armStrings(open + 1, matchingBracket(mask, open)).forEach(api)
  }
  return mints
}

/**
 * The string-literal members of the union `type <typeName> = …` that `source`
 * declares. Referenced types are not followed. Throws, naming the type, when
 * the declaration cannot be found.
 */
export function extractUnionCodes(source: string, typeName: string): string[] {
  const { code } = scan(source, 'ts')
  const header = new RegExp(`\\btype\\s+${typeName}\\s*=\\s*\\|?\\s*`).exec(code)
  if (header === null) {
    throw new Error(`union type ${typeName} not found — has it been renamed or moved? Update collectUniverse.`)
  }
  // One member: a string literal, or a referenced type (not followed).
  const member = /\s*(?:'([^'\n]*)'|"([^"\n]*)"|[A-Za-z_][\w.]*(?:<[^>]*>)?)\s*(\|)?\s*/y
  member.lastIndex = header.index + header[0].length
  const codes: string[] = []
  for (let m = member.exec(code); m !== null; m = m[3] === undefined ? null : member.exec(code)) {
    const literal = m[1] ?? m[2]
    if (literal !== undefined) codes.push(literal)
  }
  return codes
}

/**
 * The literal `error` names of the `storage_reply` messages one app source
 * builds (the plugin host's storage answers), in source order. A name passed
 * as a variable contributes nothing.
 */
export function extractStorageReplyNames(source: string): string[] {
  const { code, mask } = scan(source, 'ts')
  return [...code.matchAll(/\bt:\s*['"]storage_reply['"]/g)].flatMap((m) => {
    // The `{` of the object literal that holds this `t:`.
    let open = m.index - 1
    for (let depth = 0; open >= 0; open--) {
      if (mask[open] === '}') depth++
      else if (mask[open] === '{' && depth-- === 0) break
    }
    if (open < 0) return []
    let from = open + 1
    for (const part of splitTopLevel(mask.slice(from, matchingBracket(mask, open)))) {
      const field = /^\s*error\s*:\s*/.exec(part)
      if (field !== null) {
        const value = /^['"]([a-z][a-z0-9_]*)['"]\s*$/.exec(code.slice(from + field[0].length, from + part.length))
        return value === null ? [] : [value[1]]
      }
      from += part.length + 1
    }
    return []
  })
}

/**
 * The literal names of `new HewRefusal('name', …)` in one plugin SDK source,
 * in source order. A name passed as a variable contributes nothing.
 */
export function extractSdkRefusalNames(source: string): string[] {
  return captures(scan(source, 'ts').code, /\bnew HewRefusal\(\s*['"]([a-z][a-z0-9_]*)['"]/g)
}

/**
 * `INSTALL_<NAME>` for every name `InstallError::name` returns and
 * `MANIFEST_<NAME>` for every name `ManifestError::name` returns.
 */
export function extractPluginCodes(installErrorSource: string, manifestSource: string): string[] {
  return [
    // A name that already carries the prefix (`install_blocked`) keeps it once.
    ...nameArms(installErrorSource, 'InstallError').map((n) => `INSTALL_${n.replace(/^install_/, '').toUpperCase()}`),
    ...nameArms(manifestSource, 'ManifestError').map((n) => `MANIFEST_${n.toUpperCase()}`),
  ]
}

/** The names in the registry's generated list. */
export function parseRegistryNames(text: string): string[] {
  return text
    .split('\n')
    .map((line) => line.trim())
    .filter((line) => line !== '' && !line.startsWith('#'))
}

/** Every `pub const NAME` in `tol.rs`. */
export function tolConstantNames(tolRs: string): ReadonlySet<string> {
  return new Set(captures(scan(tolRs, 'rust').code, /\bpub const ([A-Z][A-Z0-9_]*)\s*:/g))
}

/** The kernel error enums the universe reads variants from. */
export function scrapedEnumNames(): readonly string[] {
  return SCRAPED_ENUMS.map(([name]) => name)
}

/**
 * The enums a `doc_err` arm delegates its code to that are not in `scraped`.
 * `libRs` holds `doc_err`; `kernelSources` is the concatenated source that
 * declares `DocumentError` and the types its variants wrap (an arm may reach
 * its enum through a wrapper, as `Op(KernelOpError::PushPull(inner))` does).
 * Throws when `doc_err` or a wrapped type cannot be found.
 */
export function findUnscrapedDelegations(
  libRs: string,
  kernelSources: string,
  scraped: readonly string[],
): string[] {
  const body = docErrBody(libRs)
  /** The enum `variant` of `type` wraps, as its last path segment. */
  const payload = (type: string, variant: string): string => {
    const item = enumItems(kernelSources, type).find((v) => v.name === variant)
    const m = item && /^\w+\s*\(\s*(?:\w+::)*(\w+)\s*,?\s*\)/.exec(item.text)
    if (!m) throw new Error(`doc_err matches ${type}::${variant}(…), but no type it wraps was found`)
    return m[1]
  }
  const unscraped: string[] = []
  for (const arm of body.matchAll(/\bDocumentError::(\w+)\(\s*/g)) {
    let wrapped = payload('DocumentError', arm[1])
    let rest = body.slice(arm.index + arm[0].length)
    // A nested pattern, `Op(KernelOpError::PushPull(inner))`, delegates to
    // what the innermost variant wraps.
    for (let m = /^(\w+)::(\w+)\(\s*/.exec(rest); m !== null; m = /^(\w+)::(\w+)\(\s*/.exec(rest)) {
      wrapped = payload(m[1], m[2])
      rest = rest.slice(m[0].length)
    }
    if (!scraped.includes(wrapped)) unscraped.push(wrapped)
  }
  return sorted(unscraped)
}

/** The universe of the repository at `repoRoot`, the same in every build. */
export function collectUniverse(repoRoot: string): Universe {
  const read = (path: string): string => readFileSync(resolve(repoRoot, path), 'utf8')
  /** Repository-relative paths of the files under `dir` that match. */
  const files = (dir: string, matches: RegExp, recurse = true): string[] =>
    readdirSync(resolve(repoRoot, dir), { withFileTypes: true }).flatMap((entry) => {
      const path = `${dir}/${entry.name}`
      if (entry.isDirectory()) return recurse ? files(path, matches) : []
      return matches.test(entry.name) ? [path] : []
    })

  const mints: Mint[] = []
  const add = (origin: (code: string) => string, codes: readonly string[]): void => {
    for (const code of codes) mints.push({ code, origin: origin(code) })
  }

  // Kernel enums: DocumentError's own variants, and every variant of each
  // enum that supplies a code in place of the variant that wraps it.
  const delegators = new Set(extractDocErrDelegators(read('crates/wasm-api/src/lib.rs')))
  add(
    (c) => `DocumentError::${c}`,
    extractEnumVariants(read('crates/kernel/src/document.rs'), 'DocumentError').filter((v) => !delegators.has(v)),
  )
  for (const [name, path] of SCRAPED_ENUMS) add((c) => `${name}::${c}`, extractEnumVariants(read(path), name))

  for (const [name, path, variants] of REPORTED_SKIPS) {
    const declared = extractEnumVariants(read(path), name)
    add((c) => `${name}::${c}`, declared.filter((v) => variants.includes(v)))
  }

  for (const path of files('crates/wasm-api/src', /\.rs$/, false)) {
    add((c) => `wasm-api:${c}`, extractWasmCodes(read(path)))
  }
  // The viewer mints in the same forms; its codes share the wasm-api origin.
  for (const path of files('crates/wasm-viewer/src', /\.rs$/)) {
    add((c) => `wasm-api:${c}`, extractWasmCodes(read(path)))
  }

  add(() => 'api', parseRegistryNames(read(REGISTRY_NAMES_PATH)))
  for (const crate of ['api', 'wasm-api', 'hew-cli', 'headless-render']) {
    for (const path of files(`crates/${crate}/src`, /\.rs$/)) add(() => 'api', extractRefusalApiNames(read(path)))
  }

  for (const path of files('shells/tauri/src-tauri/src', /\.rs$/)) mints.push(...extractShellCodes(read(path)))

  // `wasm/` holds the built, untracked kernel packages beside its loader.
  const appSources = files('app/src', /\.tsx?$/).filter(
    (path) => !/\.test\.tsx?$|^app\/src\/test\/|^app\/src\/wasm\/pkg|\/tools\/\w*Mock\.ts$/.test(path),
  )
  const pluginErrorNames: string[] = [...PLUGIN_FALLBACK_NAMES]
  for (const path of appSources) {
    const source = read(path)
    add((c) => `app:${c}`, plainAppCodes(source))
    pluginErrorNames.push(...extractPluginErrorNames(source), ...extractStorageReplyNames(source))
  }
  // The plugin SDK is the realm's half of the plugin host: the names it
  // throws share the `app:<name>` origin and fold the same way.
  for (const path of files('sdk/plugin/src', /\.ts$/).filter((p) => !/\.test\.ts$/.test(p))) {
    pluginErrorNames.push(...extractSdkRefusalNames(read(path)))
  }
  add((c) => `app:${c}`, extractUnionCodes(read('app/src/library/remoteFetcher.ts'), 'RemoteFetchCode'))
  add((c) => `app:${c}`, extractUnionCodes(read('app/src/library/sources.ts'), 'SourceErrorCode'))
  add((c) => `app:${c}`, extractUnionCodes(read('app/src/io/reportClient.ts'), 'ReportErrorKind'))
  add((c) => `app:${c}`, extractUnionCodes(read('app/src/io/relayClient.ts'), 'RelayErrorKind'))
  add((c) => `app:${c}`, APP_ERROR_CODES)

  add(
    () => 'plugin',
    extractPluginCodes(read('crates/plugin-host/src/error.rs'), read('crates/plugin-manifest/src/lib.rs')),
  )
  add(() => 'wrapper', [...WRAPPER_CODES])
  add(() => 'api', extractExportErrorNames(read('crates/mesh-export/src/lib.rs')))

  // Last, so every twin a PluginError name can fold into is already a key.
  const keys = new Set(mints.map((m) => m.key ?? ledgerKey(m.code)))
  for (const name of pluginErrorNames) mints.push({ code: name, origin: `app:${name}`, key: pluginErrorKey(name, keys) })

  return buildUniverse(mints)
}

/**
 * The gate. An empty list passes.
 *
 * - Budget counts are of ledger rows whose class is one of the eight.
 * - `api-only` rows hold `-` in `surfaces`, `adapts` and `sub_tolerance`.
 *   Any other class may hold `-` in `adapts` and `sub_tolerance`.
 * - An `unreviewed` row may hold `-` in `surfaces`; `unbuilt`, `late`,
 *   `justified` and `prevented` rows may not.
 * - `origin` is a `;`-joined list of the forms `Mint.origin` names; `cites`
 *   is `-` or `;`-joined rule numbers; `reopens` is not empty; `proof` is `-`
 *   for every class but `justified`.
 * - A `bad-value` message names the column.
 * - Every message names the refusal (or the class), the ledger and the rule.
 */
export function checkLedger(input: GateInput): Violation[] {
  const { universe, ledgerText, budgetText, tolConstants, proofExists } = input
  const violations: Violation[] = []
  const report = (rule: ViolationRule, name: string | undefined, what: string): void => {
    violations.push({ rule, name, message: `${what} See ${LEDGER_PATH} and DEVELOPMENT.md, the Guiding Light.` })
  }

  /** The data lines of a tab-separated file under its expected header. */
  const table = <C extends string>(path: string, text: string, columns: readonly C[]): Record<C, string>[] => {
    const lines = text
      .replace(/\n$/, '')
      .split('\n')
      .filter((line) => !line.startsWith('#'))
    if (lines[0] !== columns.join('\t')) {
      report('format', undefined, `${path} must start with the tab-separated header "${columns.join(' ')}".`)
      return []
    }
    return lines.slice(1).flatMap((line) => {
      const cells = line.split('\t')
      if (cells.length !== columns.length) {
        report('format', cells[0], `${path}: the row "${cells[0]}" has ${cells.length} cells, not ${columns.length}.`)
        return []
      }
      return [Object.fromEntries(columns.map((c, i) => [c, cells[i]])) as Record<C, string>]
    })
  }

  const rows: LedgerRow[] = table(LEDGER_PATH, ledgerText, LEDGER_COLUMNS)
  const seen = new Set<string>()
  const counts = new Map<string, number>(CLASSES.map((c) => [c, 0]))
  let previous = ''
  for (const row of rows) {
    const { name } = row
    const refusal = `Refusal "${name}"`
    if (seen.has(name)) report('duplicate-key', name, `${refusal} has more than one row; keep one per name.`)
    else if (name < previous) {
      report('unsorted', name, `${refusal} is out of order: rows are sorted by name, and it belongs before "${previous}".`)
    }
    seen.add(name)
    previous = name
    if (!universe.has(name)) {
      report('orphan-row', name, `${refusal} has a ledger row, but nothing in the code raises it. Remove the row and lower its class's count in ${BUDGET_PATH}.`)
    }

    const bad = (column: LedgerColumn, expected: string): void =>
      report('bad-value', name, `${refusal}: column ${column} holds "${row[column]}"; it must be ${expected}.`)

    if (!row.origin.split(';').every((o) => ORIGIN.test(o))) {
      bad('origin', 'a ;-joined list of Enum::Variant, wasm-api:CODE, api, app:Code, plugin or wrapper')
    }
    if (!(AREAS as readonly string[]).includes(row.area)) bad('area', `one of ${AREAS.join(', ')}`)
    if (row.tolerance !== '-' && !tolConstants.has(row.tolerance)) {
      bad('tolerance', '- or the name of a constant in crates/kernel/src/tol.rs')
    }
    if (!/^(-|\d+(;\d+)*)$/.test(row.cites)) bad('cites', '- or ;-joined rule numbers')
    if (row.reopens === '') bad('reopens', '- or the earlier decision that accepted the refusal')

    if (!(CLASSES as readonly string[]).includes(row.class)) {
      report('bad-class', name, `${refusal} has the class "${row.class}"; it must be one of ${CLASSES.join(', ')}.`)
      continue
    }
    const cls = row.class as RefusalClass
    counts.set(cls, (counts.get(cls) as number) + 1)

    if (cls === 'justified') {
      if (!isProofPath(row.proof) || !proofExists(row.proof)) {
        report('missing-proof', name, `${refusal} is classed justified, but its proof "${row.proof}" is not a file in the repository: it must be a repository-relative path with no "." or ".." segment, ending in a file name with an extension, and it must exist.`)
      }
    } else if (row.proof !== '-') bad('proof', '- for every class but justified')

    if (cls === 'api-only') {
      for (const column of ['surfaces', 'adapts', 'sub_tolerance'] as const) {
        if (row[column] !== '-') bad(column, '- for an api-only row, which no person reaches')
      }
      continue
    }
    for (const column of ['adapts', 'sub_tolerance'] as const) {
      if (!['yes', 'no', 'unsure', '-'].includes(row[column])) bad(column, 'yes, no, unsure or -')
    }
    const surfaces = row.surfaces === '-' ? [] : row.surfaces.split(',').map((s) => SURFACE.exec(s.trim())?.[1])
    if (surfaces.some((suffix) => suffix === undefined || !(SURFACE_SUFFIXES as readonly string[]).includes(suffix))) {
      bad('surfaces', `- or a comma-separated list of name:suffix, the suffix one of ${SURFACE_SUFFIXES.join(', ')}`)
    } else if (cls === 'prevented') {
      if (surfaces.length === 0 || !surfaces.every((s) => s === 'blocked' || s === 'disabled+why')) {
        report('surface-class', name, `${refusal} is classed prevented, so every surface that can raise it must be :blocked or :disabled+why; the row says "${row.surfaces}".`)
      }
    } else if (surfaces.length === 0 && cls !== 'unreviewed' && OPEN_CLASSES.includes(cls)) {
      report('surface-class', name, `${refusal} is classed ${cls}, an open defect, so its surfaces column must say where a person meets it.`)
    }
  }

  for (const [key, entry] of universe) {
    if (!seen.has(key)) {
      report('missing-row', key, `Refusal "${key}" (${entry.codes.join(', ')}; minted by ${entry.origins.join(', ')}) has no ledger row. A new refusal needs the maintainer's approval; an approved one gets a row.`)
    }
  }

  const budget = new Map<string, number>()
  const named = new Set<string>()
  for (const line of table(BUDGET_PATH, budgetText, BUDGET_COLUMNS)) {
    if (!(CLASSES as readonly string[]).includes(line.class)) {
      report('format', line.class, `${BUDGET_PATH} names "${line.class}", which is not a class.`)
    } else if (named.has(line.class)) {
      report('format', line.class, `${BUDGET_PATH} names the class ${line.class} twice.`)
    } else if (!/^\d+$/.test(line.count)) {
      report('format', line.class, `${BUDGET_PATH}: the count for ${line.class} is "${line.count}", not a whole number.`)
    } else budget.set(line.class, Number(line.count))
    named.add(line.class)
  }
  for (const cls of CLASSES) {
    if (!named.has(cls)) report('format', cls, `${BUDGET_PATH} has no row for the class ${cls}.`)
    const allowed = budget.get(cls)
    if (allowed === undefined) continue
    const count = counts.get(cls) as number
    const found = `The ledger has ${count} ${cls} rows and ${BUDGET_PATH} allows ${allowed}.`
    if (count > allowed) {
      report('over-budget', cls, `${found} Raising a count needs the maintainer's decision.`)
    } else if (count < allowed) {
      report('under-budget', cls, `${found} Lower the ${cls} budget to ${count} in the same change.`)
    }
  }
  return violations
}
