/**
 * The refusal ledger gate (DEVELOPMENT.md, the Guiding Light).
 *
 * The first half specifies the producer and the gate against fixtures; the
 * second runs them on the repository itself. A failure in "the repository"
 * means a refusal name and `corpus/refusals/` disagree: read the message.
 */

import { existsSync, readFileSync } from 'node:fs'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { describe, it, expect, vi } from 'vitest'
import { describedErrorCodes, WRAPPER_CODES } from './kernelErrors'
import {
  AREAS,
  BUDGET_COLUMNS,
  BUDGET_PATH,
  CLASSES,
  LEDGER_COLUMNS,
  LEDGER_PATH,
  OPEN_CLASSES,
  REGISTRY_NAMES_PATH,
  SURFACE_SUFFIXES,
  buildUniverse,
  checkLedger,
  collectUniverse,
  extractAppCodes,
  extractExportErrorNames,
  extractPluginCodes,
  extractRefusalApiNames,
  extractSdkRefusalNames,
  extractShellCodes,
  extractStorageReplyNames,
  extractUnionCodes,
  extractWasmCodes,
  findUnscrapedDelegations,
  ledgerKey,
  parseRegistryNames,
  scrapedEnumNames,
  tolConstantNames,
  type GateInput,
  type LedgerRow,
  type Mint,
  type RefusalClass,
  type Violation,
  type ViolationRule,
} from './test/refusalLedger'

// The repository half reads many source files; on a loaded machine (a full
// verify run next to a cargo build, a busy CI runner) the 5 s default timed
// out otherwise-passing tests. Same allowance as the jsdom suites.
vi.setConfig({ testTimeout: 20_000 })

const REPO_ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '../..')
const read = (path: string): string => readFileSync(resolve(REPO_ROOT, path), 'utf8')

// ---------------------------------------------------------------- fixtures

const PROOF = 'corpus/refusals/proof/locked.md'

const MINTS: readonly Mint[] = [
  { code: 'DistanceTooSmall', origin: 'PushPullError::DistanceTooSmall' },
  { code: 'GroupCycle', origin: 'DocumentError::GroupCycle' },
  { code: 'group_cycle', origin: 'api' },
  { code: 'LockedNode', origin: 'DocumentError::LockedNode' },
  { code: 'locked_node', origin: 'api' },
  { code: 'LockedNodeViaSharedShape', origin: 'wasm-api:LockedNodeViaSharedShape' },
  { code: 'PLUGIN_BAD_INPUT', origin: 'wasm-api:PLUGIN_BAD_INPUT' },
  { code: 'StaleDraft', origin: 'wasm-api:StaleDraft' },
  { code: 'WouldVanish', origin: 'PushPullError::WouldVanish' },
  { code: 'glTF', origin: 'wrapper' },
  { code: 'ref_invalid', origin: 'app:ref_invalid' },
]

function row(
  name: string,
  origin: string,
  cls: RefusalClass,
  surfaces: string,
  over: Partial<LedgerRow> = {},
): LedgerRow {
  const unreached = cls === 'api-only' || cls === 'unreviewed'
  return {
    name,
    origin,
    area: 'document',
    class: cls,
    surfaces,
    adapts: unreached ? '-' : 'no',
    sub_tolerance: unreached ? '-' : 'no',
    tolerance: '-',
    cites: '-',
    reopens: '-',
    proof: '-',
    note: 'fixture',
    ...over,
  }
}

/** One row per fixture universe name, sorted, every class used. */
function goodRows(): LedgerRow[] {
  return [
    row('distance_too_small', 'PushPullError::DistanceTooSmall', 'late', 'Push/Pull:toast', {
      tolerance: 'POINT_MERGE',
      cites: '4;6',
    }),
    row('gltf', 'wrapper', 'environment', 'File Import:toast', { area: 'io' }),
    row('group_cycle', 'DocumentError::GroupCycle;api', 'prevented', 'Outliner:blocked,Group:disabled+why'),
    row('locked_node', 'DocumentError::LockedNode;api', 'justified', 'Move:toast', { proof: PROOF }),
    row('locked_node_via_shared_shape', 'wasm-api:LockedNodeViaSharedShape', 'unreviewed', '-'),
    row('plugin_bad_input', 'wasm-api:PLUGIN_BAD_INPUT', 'api-only', '-', { area: 'plugin' }),
    row('ref_invalid', 'app:ref_invalid', 'api-only', '-', { area: 'library' }),
    row('stale_draft', 'wasm-api:StaleDraft', 'internal', 'Line:toast', { area: 'sketch' }),
    row('would_vanish', 'PushPullError::WouldVanish', 'unbuilt', 'Push/Pull:red,Offset:hover', {
      area: 'solids',
      adapts: 'yes',
      reopens: 'an earlier decision',
    }),
  ]
}

const ledgerText = (rows: readonly LedgerRow[]): string =>
  [LEDGER_COLUMNS.join('\t'), ...rows.map((r) => LEDGER_COLUMNS.map((c) => r[c]).join('\t'))].join('\n') + '\n'

function countsOf(rows: readonly LedgerRow[]): Record<RefusalClass, number> {
  const counts = Object.fromEntries(CLASSES.map((c) => [c, 0])) as Record<RefusalClass, number>
  for (const r of rows) if ((CLASSES as readonly string[]).includes(r.class)) counts[r.class as RefusalClass]++
  return counts
}

const budgetText = (counts: Record<string, number | string>): string =>
  [BUDGET_COLUMNS.join('\t'), ...Object.entries(counts).map(([c, n]) => `${c}\t${n}`)].join('\n') + '\n'

/** A gate input whose budget matches `rows` unless overridden. */
function input(rows: readonly LedgerRow[] = goodRows(), over: Partial<GateInput> = {}): GateInput {
  return {
    universe: buildUniverse(MINTS),
    ledgerText: ledgerText(rows),
    budgetText: budgetText(countsOf(rows)),
    tolConstants: new Set(['POINT_MERGE', 'MAKING']),
    proofExists: (p) => p === PROOF,
    ...over,
  }
}

/** The good rows with one row's columns replaced. */
function withRow(name: string, over: Partial<LedgerRow>): LedgerRow[] {
  const rows = goodRows()
  const i = rows.findIndex((r) => r.name === name)
  if (i < 0) throw new Error(`fixture has no row ${name}`)
  rows[i] = { ...rows[i], ...over }
  return rows
}

const rulesOf = (violations: readonly Violation[]): ViolationRule[] => [...new Set(violations.map((v) => v.rule))].sort()

function only(violations: readonly Violation[], rule: ViolationRule): Violation {
  expect(rulesOf(violations), JSON.stringify(violations, null, 2)).toEqual([rule])
  expect(violations).toHaveLength(1)
  return violations[0]
}

// --------------------------------------------------------------- vocabulary

describe('refusal ledger vocabulary', () => {
  it('has the eight classes worst first, four of them open', () => {
    expect(CLASSES).toEqual([
      'unreviewed', 'unbuilt', 'late', 'justified', 'prevented', 'internal', 'environment', 'api-only',
    ])
    expect(OPEN_CLASSES).toEqual(['unreviewed', 'unbuilt', 'late', 'justified'])
  })

  it('lives under corpus/refusals/', () => {
    expect(LEDGER_PATH).toBe('corpus/refusals/LEDGER.tsv')
    expect(BUDGET_PATH).toBe('corpus/refusals/BUDGET.tsv')
    expect(REGISTRY_NAMES_PATH.startsWith('corpus/refusals/')).toBe(true)
  })
})

// ---------------------------------------------------------------------- key

describe('ledger key', () => {
  it.each([
    ['WouldVanish', 'would_vanish'],
    ['PushPullObstructed', 'push_pull_obstructed'],
    ['LockedNodeViaSharedShape', 'locked_node_via_shared_shape'],
    ['Singular', 'singular'],
    ['BadVec', 'bad_vec'],
  ])('Pascal-case %s becomes snake_case %s, as refusal.rs does', (code, key) => {
    expect(ledgerKey(code)).toBe(key)
  })

  it.each([
    ['PLUGIN_BAD_INPUT', 'plugin_bad_input'],
    ['INSTALL_PACKAGE_TOO_LARGE', 'install_package_too_large'],
    ['MANIFEST_MANIFEST_MALFORMED', 'manifest_manifest_malformed'],
    ['glTF', 'gltf'],
    ['DAE', 'dae'],
    ['SKP', 'skp'],
    ['GRANT', 'grant'],
    ['ref_invalid', 'ref_invalid'],
    ['preview_only', 'preview_only'],
  ])('any other code %s is lowercased with underscores kept: %s', (code, key) => {
    expect(ledgerKey(code)).toBe(key)
  })
})

describe('the universe groups by key', () => {
  it('gives each key one entry, so keys are unique', () => {
    const u = buildUniverse(MINTS)
    expect([...u.keys()].sort()).toEqual(goodRows().map((r) => r.name))
    for (const [key, entry] of u) expect(entry.key).toBe(key)
  })

  it('a code and a registry name that share a key share a row', () => {
    const entry = buildUniverse(MINTS).get('locked_node')
    expect(entry?.codes).toEqual(['LockedNode', 'locked_node'])
    expect(entry?.origins).toEqual(['DocumentError::LockedNode', 'api'])
  })

  it('a copy key whose registry name differs has its own row', () => {
    const u = buildUniverse(MINTS)
    expect(u.get('locked_node_via_shared_shape')?.codes).toEqual(['LockedNodeViaSharedShape'])
    expect(u.get('locked_node')?.codes).not.toContain('LockedNodeViaSharedShape')
  })

  it('lists each spelling and origin once', () => {
    const entry = buildUniverse([
      { code: 'NonFinite', origin: 'MathError::NonFinite' },
      { code: 'NonFinite', origin: 'AxesFrameError::NonFinite' },
      { code: 'NonFinite', origin: 'AxesFrameError::NonFinite' },
    ]).get('non_finite')
    expect(entry?.codes).toEqual(['NonFinite'])
    expect(entry?.origins).toEqual(['AxesFrameError::NonFinite', 'MathError::NonFinite'])
  })
})

// --------------------------------------------------------------------- gate

describe('gate: a matching ledger and budget', () => {
  it('passes', () => {
    expect(checkLedger(input())).toEqual([])
  })

  it('passes a freshly seeded ledger: unreviewed rows need no surfaces yet', () => {
    const rows = goodRows().map((r) => row(r.name, r.origin, 'unreviewed', '-', { area: r.area }))
    expect(checkLedger(input(rows))).toEqual([])
  })

  it('allows # comment lines in both files', () => {
    const base = input()
    expect(
      checkLedger({
        ...base,
        ledgerText: `# the ledger\n${base.ledgerText}`,
        budgetText: `# the budget\n${base.budgetText}`,
      }),
    ).toEqual([])
  })
})

describe('gate case 1: a universe name with no ledger row fails', () => {
  it('names the refusal, the ledger path and the Guiding Light', () => {
    const rows = goodRows().filter((r) => r.name !== 'would_vanish')
    const v = only(checkLedger(input(rows)), 'missing-row')
    expect(v.name).toBe('would_vanish')
    expect(v.message).toContain('would_vanish')
    expect(v.message).toContain('corpus/refusals/LEDGER.tsv')
    expect(v.message).toContain('DEVELOPMENT.md, the Guiding Light')
  })

  it('reports every missing name', () => {
    const rows = goodRows().filter((r) => r.name !== 'would_vanish' && r.name !== 'gltf')
    const missing = checkLedger(input(rows)).filter((v) => v.rule === 'missing-row')
    expect(missing.map((v) => v.name).sort()).toEqual(['gltf', 'would_vanish'])
  })
})

describe('gate case 2: a ledger row whose name is not in the universe fails', () => {
  it('names the stale row', () => {
    const rows = [...goodRows(), row('zzz_gone', 'api', 'api-only', '-')]
    const v = only(checkLedger(input(rows)), 'orphan-row')
    expect(v.name).toBe('zzz_gone')
    expect(v.message).toContain('zzz_gone')
  })

  it('does not accept a code spelling in place of its key', () => {
    const rows = withRow('would_vanish', { name: 'wouldVanish' }).sort((a, b) => (a.name < b.name ? -1 : 1))
    expect(rulesOf(checkLedger(input(rows)))).toEqual(['missing-row', 'orphan-row'])
  })
})

describe('gate case 3: a class outside the eight fails', () => {
  it.each(['limit', 'Unbuilt', 'open', ''])('rejects class "%s"', (cls) => {
    const violations = checkLedger(input(withRow('would_vanish', { class: cls })))
    const v = only(violations, 'bad-class')
    expect(v.name).toBe('would_vanish')
  })
})

describe('gate case 4: a justified row whose proof path does not exist fails', () => {
  it('fails on a path that is not there', () => {
    const v = only(checkLedger(input(undefined, { proofExists: () => false })), 'missing-proof')
    expect(v.name).toBe('locked_node')
    expect(v.message).toContain(PROOF)
  })

  it('fails with no proof at all', () => {
    const v = only(checkLedger(input(withRow('locked_node', { proof: '-' }))), 'missing-proof')
    expect(v.name).toBe('locked_node')
  })

  // A proof is a regular file inside the repository. The gate asks
  // `proofExists`, so these cases hand it a callback that answers yes for
  // every path, as an existence check does; the gate itself must refuse.
  it.each([
    ['a parent segment', '..'],
    ['a parent segment inside the repository', 'corpus/../corpus/refusals/proof/locked.md'],
    ['a path that climbs out of the repository', '../../../../../../../../etc/hosts'],
    ['an absolute path', '/etc/hosts'],
  ])('rejects a proof with %s: %s', (_what, proof) => {
    const v = only(checkLedger(input(withRow('locked_node', { proof }), { proofExists: () => true })), 'missing-proof')
    expect(v.name).toBe('locked_node')
    expect(v.message).toContain(proof)
  })

  it('rejects a proof that is a directory, not a file', () => {
    const v = only(
      checkLedger(input(withRow('locked_node', { proof: 'corpus/refusals' }), { proofExists: () => true })),
      'missing-proof',
    )
    expect(v.name).toBe('locked_node')
  })

  it('accepts a regular file inside the repository', () => {
    expect(checkLedger(input(undefined, { proofExists: (p) => p === PROOF })).map((v) => v.rule)).not.toContain(
      'missing-proof',
    )
  })
})

describe('gate case 5: a count above its budget fails', () => {
  it('says the change needs the maintainer\'s decision', () => {
    const base = countsOf(goodRows())
    const v = only(
      checkLedger(input(undefined, { budgetText: budgetText({ ...base, unbuilt: base.unbuilt - 1 }) })),
      'over-budget',
    )
    expect(v.name).toBe('unbuilt')
    expect(v.message).toContain('unbuilt')
    expect(v.message).toMatch(/maintainer's decision/)
  })

  it.each(CLASSES)('counts the %s class', (cls) => {
    const base = countsOf(goodRows())
    const v = only(
      checkLedger(input(undefined, { budgetText: budgetText({ ...base, [cls]: base[cls] - 1 }) })),
      'over-budget',
    )
    expect(v.name).toBe(cls)
  })
})

describe('gate case 6: a count below its budget fails', () => {
  it('says to change the budget in the same change', () => {
    const base = countsOf(goodRows())
    const v = only(
      checkLedger(input(undefined, { budgetText: budgetText({ ...base, late: base.late + 1 }) })),
      'under-budget',
    )
    expect(v.name).toBe('late')
    expect(v.message).toContain('late')
    expect(v.message).toMatch(/budget/i)
    expect(v.message).toContain('same change')
  })

  it('moving a row between classes trips both counts', () => {
    const budget = budgetText(countsOf(goodRows()))
    const rows = withRow('would_vanish', { class: 'internal' })
    expect(rulesOf(checkLedger(input(rows, { budgetText: budget })))).toEqual(['over-budget', 'under-budget'])
  })
})

describe('gate case 7: a column value outside its allowed set fails', () => {
  it.each<[string, string, Partial<LedgerRow>]>([
    ['origin: empty', 'would_vanish', { origin: '' }],
    ['origin: unknown form', 'would_vanish', { origin: 'kernel' }],
    ['origin: one bad part of two', 'group_cycle', { origin: 'api;somewhere' }],
    ['area: unknown', 'would_vanish', { area: 'geometry' }],
    ['surfaces: unknown suffix', 'would_vanish', { surfaces: 'Push/Pull:popup' }],
    ['surfaces: no suffix', 'would_vanish', { surfaces: 'Push/Pull' }],
    ['surfaces: no name', 'would_vanish', { surfaces: ':toast' }],
    ['surfaces: one bad entry of two', 'would_vanish', { surfaces: 'Push/Pull:toast,Offset:loud' }],
    ['surfaces: given for api-only', 'ref_invalid', { surfaces: 'Library:toast' }],
    ['adapts: unknown', 'would_vanish', { adapts: 'maybe' }],
    ['adapts: given for api-only', 'ref_invalid', { adapts: 'no' }],
    ['sub_tolerance: unknown', 'would_vanish', { sub_tolerance: 'true' }],
    ['sub_tolerance: given for api-only', 'ref_invalid', { sub_tolerance: 'no' }],
    ['tolerance: names no tol.rs constant', 'would_vanish', { tolerance: 'NOT_A_CONSTANT' }],
    ['tolerance: a literal', 'would_vanish', { tolerance: '1e-5' }],
    ['tolerance: empty', 'would_vanish', { tolerance: '' }],
    ['cites: not rule numbers', 'would_vanish', { cites: 'rule 4' }],
    ['cites: empty', 'would_vanish', { cites: '' }],
    ['reopens: empty', 'would_vanish', { reopens: '' }],
    ['proof: given for a class other than justified', 'would_vanish', { proof: PROOF }],
  ])('%s', (_label, name, over) => {
    const violations = checkLedger(input(withRow(name, over)))
    expect(rulesOf(violations), JSON.stringify(violations, null, 2)).toEqual(['bad-value'])
    expect(violations[0].name).toBe(name)
    expect(violations[0].message).toContain(Object.keys(over)[0])
  })

  it.each(SURFACE_SUFFIXES)('accepts the surface suffix :%s', (suffix) => {
    expect(checkLedger(input(withRow('would_vanish', { surfaces: `Follow Me:${suffix}` })))).toEqual([])
  })

  it.each(AREAS)('accepts the area %s', (area) => {
    expect(checkLedger(input(withRow('would_vanish', { area })))).toEqual([])
  })

  it.each(['yes', 'no', 'unsure'])('accepts %s for adapts and sub_tolerance', (value) => {
    expect(checkLedger(input(withRow('would_vanish', { adapts: value, sub_tolerance: value })))).toEqual([])
  })

  it('accepts a tolerance that names a tol.rs constant', () => {
    expect(checkLedger(input(withRow('would_vanish', { tolerance: 'MAKING' })))).toEqual([])
  })
})

describe('gate case 8: what surfaces a class allows', () => {
  it.each(['toast', 'status', 'hover', 'red', 'disabled', 'silent'])(
    'a prevented row with a :%s surface fails',
    (suffix) => {
      const rows = withRow('group_cycle', { surfaces: `Outliner:blocked,Group:${suffix}` })
      const v = only(checkLedger(input(rows)), 'surface-class')
      expect(v.name).toBe('group_cycle')
    },
  )

  it('a prevented row with no surfaces fails', () => {
    const v = only(checkLedger(input(withRow('group_cycle', { surfaces: '-' }))), 'surface-class')
    expect(v.name).toBe('group_cycle')
  })

  it.each(['unbuilt', 'late'])('an open %s row with - for surfaces fails', (cls) => {
    const name = cls === 'late' ? 'distance_too_small' : 'would_vanish'
    const v = only(checkLedger(input(withRow(name, { surfaces: '-' }))), 'surface-class')
    expect(v.name).toBe(name)
  })

  it('a justified row with - for surfaces fails', () => {
    const v = only(checkLedger(input(withRow('locked_node', { surfaces: '-' }))), 'surface-class')
    expect(v.name).toBe('locked_node')
  })
})

describe('gate: one row per key, sorted by key', () => {
  it('a second row for a key fails', () => {
    const rows = goodRows()
    rows.splice(1, 0, rows[0])
    const v = only(checkLedger(input(rows)), 'duplicate-key')
    expect(v.name).toBe('distance_too_small')
  })

  it('rows out of order fail', () => {
    const rows = goodRows()
    ;[rows[0], rows[1]] = [rows[1], rows[0]]
    expect(rulesOf(checkLedger(input(rows)))).toEqual(['unsorted'])
  })
})

describe('gate: file shape', () => {
  it('a ledger with a wrong header fails', () => {
    const base = input()
    const ledger = base.ledgerText.replace('sub_tolerance', 'subtolerance')
    expect(rulesOf(checkLedger({ ...base, ledgerText: ledger }))).toContain('format')
  })

  it('a ledger row with a missing cell fails', () => {
    const base = input()
    const ledger = base.ledgerText.replace('\tfixture\n', '\n')
    expect(rulesOf(checkLedger({ ...base, ledgerText: ledger }))).toContain('format')
  })

  it('a budget missing a class fails', () => {
    const { 'api-only': _dropped, ...counts } = countsOf(goodRows())
    expect(rulesOf(checkLedger(input(undefined, { budgetText: budgetText(counts) })))).toContain('format')
  })

  it('a budget naming an unknown class fails', () => {
    const counts = { ...countsOf(goodRows()), limit: 0 }
    expect(rulesOf(checkLedger(input(undefined, { budgetText: budgetText(counts) })))).toContain('format')
  })

  it('a budget naming a class twice fails', () => {
    const base = input()
    const budget = `${base.budgetText}late\t1\n`
    expect(rulesOf(checkLedger({ ...base, budgetText: budget }))).toContain('format')
  })

  it.each(['', '-1', '1.5', 'one'])('a budget count of "%s" fails', (n) => {
    const counts = { ...countsOf(goodRows()), late: n }
    expect(rulesOf(checkLedger(input(undefined, { budgetText: budgetText(counts) })))).toContain('format')
  })
})

// ------------------------------------------------------------ the producer

describe('gate case 9: a code minted in an unscraped place is caught', () => {
  const kernel = `
pub enum DocumentError {
    /// A comment with a brace: }
    Sketch(SketchError),
    Op(KernelOpError),
    Mystery(crate::mystery::MysteryError),
    InvalidFrame(AxesFrameError),
    LockedNode { node: NodeId, via_shared_shape: bool },
}
pub enum KernelOpError {
    PushPull(PushPullError),
    Sticky(StickyError),
}
`
  const lib = `
fn doc_err(e: DocumentError) -> ApiError {
    match &e {
        DocumentError::Sketch(inner) => api_err(inner, &e),
        DocumentError::Op(KernelOpError::PushPull(inner)) => api_err(inner, &e),
        DocumentError::Op(KernelOpError::Sticky(inner)) => api_err(inner, &e),
        DocumentError::Mystery(inner) => api_err(inner, &e),
        DocumentError::LockedNode { via_shared_shape: true, .. } => ApiError::new("LockedNodeViaSharedShape", &e.to_string()),
        _ => api_err(&e, &e),
    }
}
`

  it('reports the enum a new doc_err arm delegates to', () => {
    expect(findUnscrapedDelegations(lib, kernel, ['SketchError', 'PushPullError', 'StickyError'])).toEqual([
      'MysteryError',
    ])
  })

  it('follows a wrapper to the inner enum', () => {
    expect(findUnscrapedDelegations(lib, kernel, ['SketchError', 'MysteryError', 'PushPullError'])).toEqual([
      'StickyError',
    ])
  })

  it('passes when every delegated enum is scraped', () => {
    expect(
      findUnscrapedDelegations(lib, kernel, ['SketchError', 'PushPullError', 'StickyError', 'MysteryError']),
    ).toEqual([])
  })

  it('throws rather than passing vacuously when doc_err is gone', () => {
    expect(() => findUnscrapedDelegations('fn other() {}', kernel, [])).toThrow(/doc_err/)
  })

  const realLib = (): string => read('crates/wasm-api/src/lib.rs')
  const realKernel = (): string => read('crates/kernel/src/document.rs') + read('crates/kernel/src/history.rs')

  it('the repository\'s doc_err delegates only to scraped enums', () => {
    expect(findUnscrapedDelegations(realLib(), realKernel(), scrapedEnumNames())).toEqual([])
  })

  it('would catch AxesFrameError being dropped from the scrape', () => {
    const without = scrapedEnumNames().filter((n) => n !== 'AxesFrameError')
    expect(findUnscrapedDelegations(realLib(), realKernel(), without)).toEqual(['AxesFrameError'])
  })
})

describe('producer: minting forms in a wasm-api source', () => {
  const source = `
    return Err(ApiError("BadAffine: twelve numbers".to_string()));
    ApiError(format!("BadVector: {e}"))
    ApiError(
        format!(
            "BadDrawing: {what}"
        ),
    )
    ApiError::new("GRANT", "unknown API connection")
    ApiError::new(
        "PLUGIN_BAD_INPUT",
        &format!("{what}: {why}"),
    )
    .ok_or_else(|| stale("StaleDraft", "draft"))
    return Err(JsError::new("BadLibrary: definitions must be strings"));
    .map_err(|e| JsError::new(&format!("BadPdfSpec: {e}")))
    JsError::new(
        &format!("SKP: unknown target"),
    )
    error_answer("ref_invalid", &reason, None)
    error_answer(
        "ref_query_refused",
        "no query",
        None,
    )
    ApiError(format!("{code}: {message}"))
    ApiError::new(&format!("MANIFEST_{}", name), &why)
    JsError::new(&e.0)
    fn error_answer(code: &str, reason: &str) -> String {}
    /// refused with stale("OnlyInADocComment", "x")
    // ApiError("OnlyInAComment: x")
`

  it('finds every literal form and nothing else', () => {
    expect([...new Set(extractWasmCodes(source))].sort()).toEqual([
      'BadAffine',
      'BadDrawing',
      'BadLibrary',
      'BadPdfSpec',
      'BadVector',
      'GRANT',
      'PLUGIN_BAD_INPUT',
      'SKP',
      'StaleDraft',
      'ref_invalid',
      'ref_query_refused',
    ])
  })
})

describe('producer: wasm-viewer minting forms', () => {
  const fixture = `
    fn node_id(kind: u8, id: u64) -> Result<NodeId, ApiError> {
        _ => Err(ApiError::new(
            "BadNodeKind",
            "node kind must be 0 (object), 1 (group), or 2 (instance)",
        )),
    }
    fn placed() { ApiError::new("NotPlaced", "no world placement for that node") }
    fn region() { self.regions.get(&id).ok_or_else(|| stale("UnknownRegion", "region"))? }
    fn closure() {
        let not_placed = || {
            ApiError::new(
                "NotPlaced",
                "that part is not under that instance in the world",
            )
        };
    }
    fn computed(code: &dyn Debug) -> ApiError { ApiError(format!("{code}: {message}")) }
    fn wrapped(e: E) -> ApiError { api_err(&e, &e) }
    // ApiError::new("OnlyInAComment", "x")
    #[cfg(test)]
    mod tests {
        fn t() { ApiError::new("TestOnlyCode", "x") }
        fn u() { stale("TestOnlyStale", "x") }
    }
`

  it('reads every literal form the viewer source mints, and nothing computed or test-only', () => {
    expect([...new Set(extractWasmCodes(fixture))].sort()).toEqual(['BadNodeKind', 'NotPlaced', 'UnknownRegion'])
  })

  it('reads the six codes the real viewer source mints', () => {
    expect([...new Set(extractWasmCodes(read('crates/wasm-viewer/src/lib.rs')))].sort()).toEqual([
      'BadNodeKind',
      'NoPartFrame',
      'NotPlaced',
      'UnknownObject',
      'UnknownRegion',
      'UnknownSketch',
    ])
  })

  it('a code only the viewer mints is a universe name the gate asks a row for', () => {
    const viewerOnly = [...new Set(extractWasmCodes(fixture))].map((code) => ({ code, origin: `wasm-api:${code}` }))
    const violations = checkLedger(input(goodRows(), { universe: buildUniverse(viewerOnly) }))
    const missing = violations.filter((v) => v.rule === 'missing-row').map((v) => v.name)
    expect(missing).toEqual(expect.arrayContaining(['bad_node_kind', 'not_placed', 'unknown_region']))
  })
})

describe('producer: Refusal::api names', () => {
  it('reads literals and same-file constants, not computed names', () => {
    const source = `
pub const PREVIEW_ONLY: &str = "preview_only";
fn a() { Refusal::api("compute_busy", "x") }
fn b() {
    Refusal::api(
        "plugin_unavailable",
        "y",
    )
}
fn c() { Refusal::api(PREVIEW_ONLY, "z") }
fn d(e: E) { Refusal::api(e.name(), "z") }
fn e(name: &str) { Refusal::api(&name, "z") }
// Refusal::api("only_in_a_comment", "z")
`
    expect([...new Set(extractRefusalApiNames(source))].sort()).toEqual([
      'compute_busy',
      'plugin_unavailable',
      'preview_only',
    ])
  })
})

describe('producer: mesh-export ExportError::name arms', () => {
  it('reads every literal arm of name(), and no message text', () => {
    const source = `
impl ExportError {
    pub fn name(&self) -> &'static str {
        match self {
            ExportError::NothingToExport => "nothing_to_export",
            ExportError::Failed(_) => "export_failed",
            ExportError::StlIntegrity(_) => "export_failed",
            ExportError::TooManyOccurrences => "too_many_occurrences",
            ExportError::NewArm => "new_arm_name",
        }
    }

    pub fn message(&self) -> String {
        match self {
            ExportError::Failed(_) => "a sentence, not a name".to_string(),
        }
    }
}
`
    expect([...new Set(extractExportErrorNames(source))].sort()).toEqual([
      'export_failed',
      'new_arm_name',
      'nothing_to_export',
      'too_many_occurrences',
    ])
  })

  it('reads the four names the real mesh-export source returns', () => {
    expect([...new Set(extractExportErrorNames(read('crates/mesh-export/src/lib.rs')))].sort()).toEqual([
      'export_failed',
      'host_capability_missing',
      'nothing_to_export',
      'too_many_occurrences',
    ])
  })
})

describe('producer: app TypeScript codes', () => {
  it('reads thrown "Code: ..." errors and fail(\'code\')', () => {
    const source = `
      throw new Error('StaleReference: gone')
      throw new Error("UnknownRegion: no such region")
      throw new Error(\`BadSpec: \${why}\`)
      throw new Error('a plain sentence')
      return fail('network')
      return { ...fail('catalog_invalid'), cached }
      const x = fail('source_removed', { reason })
      // throw new Error('OnlyInAComment: x')
    `
    expect([...new Set(extractAppCodes(source))].sort()).toEqual([
      'BadSpec',
      'StaleReference',
      'UnknownRegion',
      'catalog_invalid',
      'network',
      'source_removed',
    ])
  })
})

describe('producer: app TypeScript messages that are not codes', () => {
  it('a message prefixed with the throwing class name is not a code', () => {
    expect(extractAppCodes("throw new Error('SceneRenderer: a print pass is already active')")).toEqual([])
  })
})

describe('producer: app TypeScript errors that are returned or assigned', () => {
  it('reads the code of an error that is returned, assigned or passed on, not only thrown', () => {
    const source = `
      return new Error("Foo: x")
      const e = new Error('Bar: y')
      reject(new Error(\`Baz: z\`))
    `
    expect([...new Set(extractAppCodes(source))].sort()).toEqual(['Bar', 'Baz', 'Foo'])
  })

  it('reads no class or module prefix and no message without a Code: prefix, in any form', () => {
    // SceneRenderer is the only class-prefixed message in app/src (SceneRenderer.ts).
    const source = `
      throw new Error('SceneRenderer: a print pass is already active')
      return new Error('SceneRenderer: a print pass is already active')
      reject(req.error ?? new Error('IDBRequest failed'))
      if (!res.ok) throw new Error(\`HTTP \${res.status}\`)
      throw new Error('Printing is not available here')
      const e = new Error('a plain sentence')
    `
    expect(extractAppCodes(source)).toEqual([])
  })
})

describe('producer: app TypeScript PluginError names', () => {
  // A PluginError's first argument is a refusal name the plugin page and its
  // callers branch on. The name is minted in the app, so the gate must read it.
  it('reads a PluginError name on one line and across lines', () => {
    const source = `
      throw new PluginError('invalid_id', \`"\${id}" is not a plugin id Hew accepts.\`)
      return new PluginError(
        'locks_unavailable',
        'Another window is writing this plugin.',
      )
      // throw new PluginError('only_in_a_comment', 'x')
    `
    expect([...new Set(extractAppCodes(source))].sort()).toEqual(['invalid_id', 'locks_unavailable'])
  })

  it('reads the literal fallback in pluginError.ts', () => {
    expect(extractAppCodes("if (m === null) return new PluginError('unknown', raw)")).toEqual(['unknown'])
  })

  it('reads no name from a PluginError whose name is a variable or the error itself', () => {
    const source = `
      throw new PluginError(name, m[2])
      return new PluginError(e)
    `
    expect(extractAppCodes(source)).toEqual([])
  })
})

describe('producer: app TypeScript code unions', () => {
  const source = `
export type OtherCode = 'not_this_one'

export type SourceErrorCode =
  | RemoteFetchCode
  | 'ref_invalid' // the text is not a source reference
  | 'no_source' // every candidate failed ("This address | does not have a 'source'")
  /** 'only_in_a_comment' */
  | 'catalog_invalid'

export interface Failure {
  confirm?: 'replace_item' | 'replace_changes'
}
`

  it('reads the literal members of the named union and nothing else', () => {
    expect([...extractUnionCodes(source, 'SourceErrorCode')].sort()).toEqual([
      'catalog_invalid',
      'no_source',
      'ref_invalid',
    ])
  })

  it('reads a union written on one line', () => {
    expect(extractUnionCodes(source, 'OtherCode')).toEqual(['not_this_one'])
  })

  it('throws rather than passing vacuously when the union is gone', () => {
    expect(() => extractUnionCodes(source, 'RemoteFetchCode')).toThrow(/RemoteFetchCode/)
  })
})

describe('producer: Tauri shell codes', () => {
  const source = `
    return Err(refusal("plugins_disabled", why));
    refusal(
        "request_gone",
        "That request is no longer waiting.",
    )
    BusRefusal::new("plugin_blocked", "This plugin is blocked.")
    return Err(BusRefusal::new(
        "reload_too_soon",
        "Try again.",
    ));
    let name = match e {
        InstallError::NotInstalled(_) => "not_installed",
        InstallError::StorageUnreadable => "storage_unreadable",
        _ => "io",
    };
    BusRefusal::new(name, &e.explanation())
    Err(Refused::new("invalid_focus", format!("not {other}")))
    return Err(Refused {
        name: "ambiguous_document",
        explanation: format!("matches {n} documents"),
        detail: json!({}),
    });
    return Err(Refused {
        name: match e.refusal.as_str() {
            "unknown_document" => "unknown_document",
            "format_mismatch" => "format_mismatch",
            _ => "save_failed",
        },
        explanation: e.message,
    });
    return Err(OpError {
        refusal: "window_not_ready".into(),
        message: "The window did not answer in time.".into(),
    });
    report = Some(WatchEvent::Problem {
        id: id.clone(),
        refusal: "folder_missing",
    });
    report = Some(WatchEvent::Problem { id, refusal: e.name() });
    format!("{}: {}", e.name(), e.explanation())
    Refused::new(r.name, r.explanation)
    return Err("recovery_write: missing meta header".to_owned());
    return Err(format!("read_file: {path:?} is not a user-approved path"));
    .ok_or("extract_ttc_face: truncated ttcf header")?;
    eprintln!("hew: the plugin activity writer did not start: {e}");
    // refusal("only_in_a_comment", "x")
    /// BusRefusal::new("only_in_a_doc_comment", "x")

#[cfg(test)]
mod tests {
    fn t() { refusal("only_in_tests", "x"); }
}
`

  const minted = (): string[] => [...new Set(extractShellCodes(source).map((m) => `${m.code} ${m.origin}`))].sort()

  it('reads every coded form, with its origin, and no plain string', () => {
    expect(minted()).toEqual([
      'ambiguous_document api',
      'folder_missing app:folder_missing',
      'format_mismatch api',
      'invalid_focus api',
      'io api',
      'not_installed api',
      'plugin_blocked api',
      'plugins_disabled app:plugins_disabled',
      'reload_too_soon api',
      'request_gone app:request_gone',
      'save_failed api',
      'storage_unreadable api',
      'unknown_document api',
      'window_not_ready api',
    ])
  })

  const SHELL = 'shells/tauri/src-tauri/src'

  it.each<[string, string, string, string]>([
    // [form, file, code, origin]
    ['refusal()', 'plugins/plugins.rs', 'window_not_allowed', 'app:window_not_allowed'],
    ['refusal()', 'plugins/plugins.rs', 'request_gone', 'app:request_gone'],
    ['refusal()', 'plugins/plugins.rs', 'uninstall_declined', 'app:uninstall_declined'],
    ['BusRefusal::new', 'plugins/plugins.rs', 'request_dismissed', 'api'],
    ['bus_refusal match arm', 'plugins/plugins.rs', 'no_plugin_dir', 'api'],
    ['refusal()', 'plugins/plugin_data.rs', 'console_rate_limited', 'app:console_rate_limited'],
    ['refusal()', 'plugins/plugin_data.rs', 'invalid_level', 'app:invalid_level'],
    ['refusal()', 'plugins/plugin_data.rs', 'invalid_state', 'app:invalid_state'],
    ['BusRefusal::new', 'plugins/plugin_data.rs', 'reload_too_soon', 'api'],
    ['BusRefusal::new ahead of a return', 'plugins/plugin_data.rs', 'installed_unreadable', 'api'],
    ['let name = match arm', 'plugins/plugin_data.rs', 'storage_unreadable', 'api'],
    ['WatchEvent::Problem', 'plugins/dev_watch.rs', 'folder_missing', 'app:folder_missing'],
    ['Refused::new', 'live_router.rs', 'invalid_focus', 'api'],
    ['Refused literal', 'live_router.rs', 'ambiguous_document', 'api'],
    ['Refused literal', 'live_router.rs', 'file_open_elsewhere', 'api'],
    ['Refused name match arm', 'live_router.rs', 'format_mismatch', 'api'],
    ['OpError refusal', 'live_router.rs', 'window_not_ready', 'api'],
  ])('%s in %s: %s', (_form, file, code, origin) => {
    expect(extractShellCodes(read(`${SHELL}/${file}`))).toContainEqual({ code, origin })
  })

  it.each<[string, string]>([
    ['main.rs', 'recovery_write'],
    ['main.rs', 'read_file'],
    ['main.rs', 'library_reveal'],
    ['main.rs', 'percent_decode'],
  ])('takes no code from the plain strings of %s: %s', (file, prefix) => {
    const source = read(`${SHELL}/${file}`)
    expect(source).toContain(`"${prefix}: `)
    expect(extractShellCodes(source).map((m) => m.code)).not.toContain(prefix)
  })

  // The collection splitter lives in pdfwrite, shared with hew-cli; its plain
  // strings still reach the app through the shell's read_font_file.
  it('takes no code from the plain strings of the collection splitter', () => {
    const source = read('crates/pdfwrite/src/sysfont.rs')
    expect(source).toContain('"extract_ttc_face: ')
    expect(extractShellCodes(source).map((m) => m.code)).not.toContain('extract_ttc_face')
  })
})

describe('producer: Tauri shell `let name = match` ahead of Refused', () => {
  const apiNames = (source: string): string[] =>
    [...new Set(extractShellCodes(source).filter((m) => m.origin === 'api').map((m) => m.code))].sort()

  it('reads the arms of a let name = match whose block builds Refused { name, .. }', () => {
    const source = `
    let name = match e.refusal.as_str() {
        "ghost_a" => "ghost_a",
        _ => "save_failed",
    };
    return Err(Refused {
        name,
        explanation: e.message,
        detail: json!({}),
    });
`
    expect(apiNames(source)).toEqual(['ghost_a', 'save_failed'])
  })

  it('reads the arms of a fn that returns the refusal name', () => {
    const source = `
fn ghost_refusal_name(refusal: &str) -> &'static str {
    match refusal {
        "ghost_a" => "ghost_a",
        _ => "save_failed",
    }
}

fn weight_name(weight: u16) -> &'static str {
    match weight {
        _ => "ghost_b",
    }
}
`
    expect(apiNames(source)).toEqual(['ghost_a', 'save_failed'])
  })

  it('reads the real live_router.rs arms of the window-close match', () => {
    const minted = extractShellCodes(read('shells/tauri/src-tauri/src/live_router.rs'))
    expect(minted).toContainEqual({ code: 'unsaved_changes', origin: 'api' })
  })
})

describe('producer: plugin install and manifest names', () => {
  it('prefixes every name each error enum returns', () => {
    const install = `
impl InstallError {
    pub fn name(&self) -> &'static str {
        match self {
            InstallError::Manifest(e) => e.name(),
            InstallError::PackageTooLarge => "package_too_large",
            InstallError::StorageQuota | InstallError::DataQuota => "storage_quota",
            InstallError::Io(_) => "io",
        }
    }
    pub fn explanation(&self) -> String { "not_a_name".to_string() }
}
`
    const manifest = `
impl ManifestError {
    pub fn name(&self) -> &'static str {
        match self {
            ManifestError::Json(text) if is_unknown_field_error(text) => "manifest_unknown_field",
            ManifestError::NameTooLong => "name_too_long",
        }
    }
}
`
    expect([...new Set(extractPluginCodes(install, manifest))].sort()).toEqual([
      'INSTALL_IO',
      'INSTALL_PACKAGE_TOO_LARGE',
      'INSTALL_STORAGE_QUOTA',
      'MANIFEST_MANIFEST_UNKNOWN_FIELD',
      'MANIFEST_NAME_TOO_LONG',
    ])
  })
})

// ---------------------------------------------------------- the repository

describe('the repository: corpus/refusals/ matches the code', () => {
  it('LEDGER.tsv and BUDGET.tsv pass the gate', () => {
    const violations = checkLedger({
      universe: collectUniverse(REPO_ROOT),
      ledgerText: read(LEDGER_PATH),
      budgetText: read(BUDGET_PATH),
      tolConstants: tolConstantNames(read('crates/kernel/src/tol.rs')),
      proofExists: (p) => existsSync(resolve(REPO_ROOT, p)),
    })
    expect(violations.map((v) => `${v.rule}: ${v.message}`)).toEqual([])
  })

  it('reads the tolerance constants out of tol.rs', () => {
    const names = tolConstantNames(read('crates/kernel/src/tol.rs'))
    expect(names.has('POINT_MERGE')).toBe(true)
    expect(names.has('MAKING')).toBe(true)
    expect(names.size).toBeGreaterThanOrEqual(60)
  })

  it('the committed registry list holds every refusal the generated SDK declares', () => {
    // hewApi.gen.ts is generated from the same Registry::reference().
    const declared = new Set<string>()
    for (const m of read('app/src/api/hewApi.gen.ts').matchAll(/^ \* Refusals: (.*)$/gm)) {
      if (m[1] !== 'none.') for (const n of m[1].split(', ')) declared.add(n)
    }
    expect(declared.size).toBeGreaterThan(200)
    const listed = parseRegistryNames(read(REGISTRY_NAMES_PATH))
    expect(listed).toEqual([...new Set(listed)].sort())
    expect([...declared].filter((n) => !listed.includes(n))).toEqual([])
    const universe = collectUniverse(REPO_ROOT)
    expect(listed.filter((n) => !universe.get(n)?.origins.includes('api'))).toEqual([])
  })

  it('covers every code the app has copy for', () => {
    const universe = collectUniverse(REPO_ROOT)
    expect(describedErrorCodes().filter((c) => !universe.has(ledgerKey(c)))).toEqual([])
  })
})

describe('the repository: the universe holds a known name from every source', () => {
  let cached: ReturnType<typeof collectUniverse> | undefined
  const universe = (): ReturnType<typeof collectUniverse> => (cached ??= collectUniverse(REPO_ROOT))

  it.each<[string, string, string]>([
    // [where it comes from, code, origin]
    ['a DocumentError variant of its own', 'GroupCycle', 'DocumentError::GroupCycle'],
    ['a delegated kernel enum', 'WouldVanish', 'PushPullError::WouldVanish'],
    ['AxesFrameError behind InvalidAxesFrame', 'LeftHanded', 'AxesFrameError::LeftHanded'],
    ['wasm-api lib.rs ApiError', 'BadRadialKind', 'wasm-api:BadRadialKind'],
    ['wasm-api lib.rs ApiError::new', 'LockedNodeViaSharedShape', 'wasm-api:LockedNodeViaSharedShape'],
    ['wasm-api lib.rs JsError::new', 'BadPdfSpec', 'wasm-api:BadPdfSpec'],
    ['wasm-api curves_api.rs', 'RenderFailed', 'wasm-api:RenderFailed'],
    ['wasm-api draft_api.rs stale()', 'StaleDraft', 'wasm-api:StaleDraft'],
    ['wasm-api scenes_api.rs', 'BadDisplay', 'wasm-api:BadDisplay'],
    ['wasm-api plugins_api.rs', 'PLUGIN_BAD_INPUT', 'wasm-api:PLUGIN_BAD_INPUT'],
    ['wasm-api sources_api.rs error_answer()', 'ref_query_refused', 'wasm-api:ref_query_refused'],
    ['the registry alone (answered by the desktop shell)', 'last_document', 'api'],
    ['Refusal::api in crates/api, undeclared in the registry', 'plugin_unavailable', 'api'],
    ['Refusal::api through a constant', 'preview_only', 'api'],
    ['Refusal::api in wasm-api live.rs', 'nothing_to_exit', 'api'],
    ['Refusal::api in headless-render', 'too_many_objects', 'api'],
    ['Refusal::api in hew-cli', 'bad_library_category', 'api'],
    ['an app TypeScript throw', 'StaleReference', 'app:StaleReference'],
    ['APP_ERROR_CODES', 'EnterRefused', 'app:EnterRefused'],
    ['library/sources.ts fail()', 'not_enough_space', 'app:not_enough_space'],
    ['library/remoteFetcher.ts RemoteFetchCode', 'too_many_redirects', 'app:too_many_redirects'],
    ['RemoteFetchCode, web only', 'offline', 'app:offline'],
    ['library/sources.ts SourceErrorCode', 'unavailable_other_source', 'app:unavailable_other_source'],
    ['library/sources.ts SourceErrorCode', 'hash_mismatch', 'app:hash_mismatch'],
    ['wasm-viewer ApiError::new, multi-line', 'NotPlaced', 'wasm-api:NotPlaced'],
    ['wasm-viewer ApiError::new', 'NoPartFrame', 'wasm-api:NoPartFrame'],
    ['wasm-viewer node_id()', 'BadNodeKind', 'wasm-api:BadNodeKind'],
    ['wasm-viewer stale()', 'UnknownObject', 'wasm-api:UnknownObject'],
    ['wasm-viewer stale()', 'UnknownSketch', 'wasm-api:UnknownSketch'],
    ['ReportErrorKind, a camelCase member', 'rateLimited', 'app:rateLimited'],
    ['RelayErrorKind, a camelCase member', 'notARelay', 'app:notARelay'],
    ['the Tauri shell, plugin commands', 'window_not_allowed', 'app:window_not_allowed'],
    ['the Tauri shell, plugin data commands', 'console_rate_limited', 'app:console_rate_limited'],
    ['the Tauri shell, folder watcher', 'folder_missing', 'app:folder_missing'],
    ['a kernel ingest skip', 'NonPlanarFace', 'TopologyError::NonPlanarFace'],
    ['the Tauri shell, plugin bus', 'reload_too_soon', 'api'],
    ['the Tauri shell, live router', 'file_open_elsewhere', 'api'],
    ['a plugin install name', 'INSTALL_PACKAGE_NOT_STORE_ONLY', 'plugin'],
    ['a plugin install name that mentions the manifest', 'INSTALL_MANIFEST_MISSING', 'plugin'],
    ['a plugin manifest name', 'MANIFEST_NAME_TOO_LONG', 'plugin'],
  ])('%s: %s', (_where, code, origin) => {
    const entry = universe().get(ledgerKey(code))
    expect(entry, `no universe entry for ${code}`).toBeDefined()
    expect(entry?.codes).toContain(code)
    expect(entry?.origins).toContain(origin)
  })

  it.each([...WRAPPER_CODES])('the importer wrapper code %s', (code) => {
    expect(universe().get(ledgerKey(code))?.origins).toContain('wrapper')
  })

  it('not_in_plane lists the app origin app:NotInPlane, minted by a returned error', () => {
    // transformSelection.ts builds it with `return new Error("NotInPlane: …")`.
    expect(universe().get(ledgerKey('NotInPlane'))?.origins).toContain('app:NotInPlane')
  })

  it('a kernel code and its registry name share one entry', () => {
    expect(universe().get('group_cycle')?.origins).toEqual(
      expect.arrayContaining(['DocumentError::GroupCycle', 'api']),
    )
  })

  it('LockedNodeViaSharedShape has an entry apart from locked_node', () => {
    expect(universe().get('locked_node')?.codes).not.toContain('LockedNodeViaSharedShape')
    expect(universe().get('locked_node_via_shared_shape')?.codes).toContain('LockedNodeViaSharedShape')
  })

  it('a delegating DocumentError variant is not a name of its own', () => {
    const origins = [...universe().values()].flatMap((e) => e.origins)
    expect(origins).not.toContain('DocumentError::InvalidAxesFrame')
    expect(origins).not.toContain('DocumentError::Sketch')
    expect(origins).not.toContain('DocumentError::Op')
  })

  it('takes no app code from the draft and plane-unit mocks', () => {
    // Only tools/draftMock.ts, tools/planeUnitsMock.ts and test support throw these from app/src.
    for (const code of ['DraftAlreadyOpen', 'StaleDraft', 'PointOffPlane', 'OffsetCollapsed', 'UnknownRegion']) {
      expect(universe().get(ledgerKey(code))?.origins ?? [], code).not.toContain(`app:${code}`)
    }
  })

  it('does not take the SceneRenderer message for a code', () => {
    expect(universe().has(ledgerKey('SceneRenderer'))).toBe(false)
  })

  it('takes no command-name prefix of a plain Tauri string for a code', () => {
    for (const prefix of ['recovery_write', 'read_file', 'write_file', 'library_reveal', 'percent_decode', 'extract_ttc_face']) {
      expect(universe().has(prefix), prefix).toBe(false)
    }
  })

  it('takes only the reported skip from TopologyError', () => {
    const origins = [...universe().values()].flatMap((e) => e.origins)
    expect(origins.filter((o) => o.startsWith('TopologyError::'))).toEqual(['TopologyError::NonPlanarFace'])
  })

  it('takes nothing from test support files', () => {
    // app/src/test/opfsFake.ts throws these.
    expect(universe().has('not_found_error')).toBe(false)
    expect(universe().has('invalid_modification_error')).toBe(false)
  })
})

describe('the repository: the report and relay error kinds are universe names', () => {
  let cached: ReturnType<typeof collectUniverse> | undefined
  const universe = (): ReturnType<typeof collectUniverse> => (cached ??= collectUniverse(REPO_ROOT))
  const REPORT_KINDS = extractUnionCodes(read('app/src/io/reportClient.ts'), 'ReportErrorKind')
  const RELAY_KINDS = extractUnionCodes(read('app/src/io/relayClient.ts'), 'RelayErrorKind')

  it('ReportErrorKind declares the members the report client uses', () => {
    expect(REPORT_KINDS).toEqual([
      'invalid',
      'tooLarge',
      'rateLimited',
      'unfinishedUpload',
      'full',
      'unreachable',
      'tls',
      'status',
      'offline',
    ])
  })

  it('RelayErrorKind declares the members the relay client uses', () => {
    expect(RELAY_KINDS).toEqual([
      'invalidOrigin',
      'io',
      'unreachable',
      'tls',
      'unauthorized',
      'full',
      'tooLarge',
      'notARelay',
      'status',
    ])
  })

  it.each([...REPORT_KINDS, ...RELAY_KINDS])('%s has a universe entry with an app: origin', (code) => {
    const entry = universe().get(ledgerKey(code))
    expect(entry, `no universe entry for ${code}`).toBeDefined()
    expect(entry?.codes).toContain(code)
    expect(entry?.origins).toContain(`app:${code}`)
  })

  it('keys a camelCase member by its lowercase, so tooLarge is toolarge', () => {
    const entry = universe().get('toolarge')
    expect(entry?.codes).toEqual(['tooLarge'])
    expect(entry?.origins).toEqual(['app:tooLarge'])
    expect(universe().has('tooLarge')).toBe(false)
    expect(universe().get('too_large')?.codes ?? []).not.toContain('tooLarge')
  })

  it('keys unfinishedUpload as unfinishedupload, not unfinished_upload', () => {
    expect(universe().get('unfinishedupload')?.origins).toContain('app:unfinishedUpload')
    expect(universe().has('unfinished_upload')).toBe(false)
  })
})

describe('the repository: the Library and image refusal unions have universe keys', () => {
  let cached: ReturnType<typeof collectUniverse> | undefined
  const universe = (): ReturnType<typeof collectUniverse> => (cached ??= collectUniverse(REPO_ROOT))

  it('every SourceWasmErrorCode member has a universe key', () => {
    const members = extractUnionCodes(read('app/src/library/sourcesWasm.ts'), 'SourceWasmErrorCode')
    expect(members).toHaveLength(9)
    expect(members.filter((m) => !universe().has(ledgerKey(m)))).toEqual([])
  })

  it('every ImageRefusal member has a universe key', () => {
    const members = extractUnionCodes(read('app/src/tools/imageInfo.ts'), 'ImageRefusal')
    expect(members).toEqual(['ImageUnreadable', 'ImageTooLarge'])
    expect(members.filter((m) => !universe().has(ledgerKey(m)))).toEqual([])
  })
})

describe('the repository: PluginError names the app mints', () => {
  let cached: ReturnType<typeof collectUniverse> | undefined
  const universe = (): ReturnType<typeof collectUniverse> => (cached ??= collectUniverse(REPO_ROOT))
  /** The first cell of every data row of LEDGER.tsv. */
  const ledgerNames = (): string[] =>
    read(LEDGER_PATH)
      .split('\n')
      .filter((line) => line !== '' && !line.startsWith('#'))
      .slice(1)
      .map((line) => line.split('\t')[0])

  // A name whose install_ or manifest_ twin is in the universe folds into that
  // twin's key: the gate asks a row for the prefixed key, not for a second row
  // under the bare name. Only a name with no twin keeps a key of its own.
  it.each<[string, string]>([
    ['package_path_invalid', 'install_package_path_invalid'],
    ['unknown_permission', 'manifest_unknown_permission'],
    ['no_previous_version', 'install_no_previous_version'],
    ['manifest_missing', 'install_manifest_missing'],
    ['command_name_taken', 'install_command_name_taken'],
    ['dependency_missing', 'install_dependency_missing'],
    ['storage_quota', 'install_storage_quota'],
    ['storage_key_invalid', 'install_storage_key_invalid'],
    ['pending_unknown', 'install_pending_unknown'],
    ['pending_stale', 'install_pending_stale'],
    ['pending_expired', 'install_pending_expired'],
    ['package_unreadable', 'install_package_unreadable'],
    ['package_too_large', 'install_package_too_large'],
    ['document_id_invalid', 'install_document_id_invalid'],
  ])('%s folds into the key of its twin %s', (name, twin) => {
    expect(universe().has(name), `${name} should not have a key of its own`).toBe(false)
    expect(universe().get(twin)?.origins).toContain(`app:${name}`)
  })

  // No install_ or manifest_ twin, so each needs its own key. `unknown` and
  // `storage_unavailable` are the fallbacks pluginError.ts and hostCore.ts
  // return when a message or a name is unreadable.
  const OWN_KEYS = ['invalid_id', 'locks_unavailable', 'storage_value_invalid', 'unsupported', 'unknown', 'storage_unavailable']

  it.each(OWN_KEYS)('%s is a universe name of its own, minted by the app', (name) => {
    expect(universe().get(ledgerKey(name))?.origins).toContain(`app:${name}`)
  })

  it.each(OWN_KEYS)('%s has a ledger row', (name) => {
    expect(ledgerNames()).toContain(name)
  })
})

describe('producer: app storage_reply error names', () => {
  // The host answers a plugin's storage call with a `storage_reply`; its
  // `error` literal is the refusal name the SDK throws as a HewRefusal. A
  // literal is minted in the app, so the gate must read it.
  it('reads the error literal of a storage_reply on one line', () => {
    const source = "reply({ t: 'storage_reply', id: m.id, scope: 'document', ok: false, error: 'document_changed' })"
    expect(extractStorageReplyNames(source)).toEqual(['document_changed'])
  })

  it('reads the error literal when the fields are split across lines and error comes first', () => {
    const source = `
      reply({
        error: 'quota_full',
        ok: false,
        t: 'storage_reply',
      })
    `
    expect(extractStorageReplyNames(source)).toEqual(['quota_full'])
  })

  it('reads no name from a variable error, a successful reply, or another message', () => {
    const source = `
      const fail = (e) => reply({ t: 'storage_reply', id: m.id, scope, ok: false, error: refusalName(e) })
      reply({ t: 'storage_reply', id: m.id, scope, ok: true, value: pending.value })
      post({ t: 'storage_write', error: 'not_a_reply' })
    `
    expect(extractStorageReplyNames(source)).toEqual([])
  })
})

describe('producer: plugin SDK HewRefusal names', () => {
  // The SDK's `new HewRefusal(name, explanation, detail?)` mints the names a
  // plugin's caller branches on. The SDK's forms in core.ts: a single-quoted
  // literal with an explanation, a literal with a template explanation, a
  // literal split across lines, and a literal with a detail argument. A
  // variable name (`new HewRefusal(name, …)`) contributes nothing.
  it('reads the literal name of each constructor form, in source order', () => {
    const source = `
      throw new HewRefusal('storage_key_invalid', STORAGE_TEXT.storage_key_invalid)
      throw new HewRefusal("file_missing", \`The plugin has no file "\${cut(path, 200)}".\`)
      return Promise.reject(new HewRefusal(
        'storage_value_too_large',
        'A stored value is too long.',
      ))
      throw new HewRefusal('quota_full', 'Full.', { used: 10 })
    `
    expect(extractSdkRefusalNames(source)).toEqual([
      'storage_key_invalid',
      'file_missing',
      'storage_value_too_large',
      'quota_full',
    ])
  })

  it('reads no name from a variable, a TypeError, or a comment', () => {
    const source = `
      const failed = new HewRefusal(name, STORAGE_TEXT[name] ?? STORAGE_TEXT.storage_unavailable)
      throw new TypeError('a storage key is a non-empty string')
      // throw new HewRefusal('only_in_a_comment', 'x')
    `
    expect(extractSdkRefusalNames(source)).toEqual([])
  })
})

describe('the repository: refusals the host and the plugin SDK answer a plugin', () => {
  let cached: ReturnType<typeof collectUniverse> | undefined
  const universe = (): ReturnType<typeof collectUniverse> => (cached ??= collectUniverse(REPO_ROOT))

  // Each name is minted in the app (plugins/hostCore.ts `storage_reply`, or
  // the SDK's `new HewRefusal` in sdk/plugin/src/core.ts, which lives beside
  // the app and is read under the same `app:<name>` origin). Each is a
  // universe name of its own: no install_ or manifest_ twin.
  it.each(['document_changed', 'storage_value_too_large', 'file_missing'])(
    '%s is a universe name minted by the app',
    (name) => {
      expect(universe().get(ledgerKey(name))?.origins).toContain(`app:${name}`)
    },
  )

  it('reads the document_changed refusal from the storage_reply in hostCore.ts', () => {
    expect(extractStorageReplyNames(read('app/src/plugins/hostCore.ts'))).toContain('document_changed')
  })

  it('reads the SDK refusal names from core.ts, including the two the SDK throws itself', () => {
    expect(extractSdkRefusalNames(read('sdk/plugin/src/core.ts'))).toEqual(
      expect.arrayContaining(['storage_value_too_large', 'file_missing']),
    )
  })
})

describe('the touching-holes refusal (Push/Pull through to the far side)', () => {
  function rowOf(name: string): Record<string, string> | undefined {
    const lines = read(LEDGER_PATH).split('\n').filter((l) => l !== '' && !l.startsWith('#'))
    const [, ...rows] = lines
    const found = rows.map((l) => l.split('\t')).find((cells) => cells[0] === name)
    return found === undefined ? undefined : Object.fromEntries(LEDGER_COLUMNS.map((c, i) => [c, found[i]]))
  }

  it('has its ledger row: prevented, a blocked surface, no adaptation', () => {
    const r = rowOf('touching_holes_through')
    expect(r, 'row touching_holes_through').toBeDefined()
    expect(r).toMatchObject({
      origin: 'PushPullError::TouchingHolesThrough',
      area: 'solids',
      class: 'prevented',
      surfaces: 'Push/Pull:blocked',
      adapts: 'no',
    })
  })

  it('is counted in the budget: the prevented count equals the prevented rows', () => {
    const budget = new Map(
      read(BUDGET_PATH)
        .split('\n')
        .filter((l) => l !== '' && !l.startsWith('#'))
        .map((l) => l.split('\t') as [string, string]),
    )
    const [, ...rows] = read(LEDGER_PATH)
      .split('\n')
      .filter((l) => l !== '' && !l.startsWith('#'))
    const prevented = rows.filter((l) => l.split('\t')[LEDGER_COLUMNS.indexOf('class')] === 'prevented').length
    expect(rowOf('touching_holes_through')?.class).toBe('prevented')
    expect(budget.get('prevented')).toBe(String(prevented))
  })

  it('names the code in the universe and has app copy that is the ledger sentence', () => {
    const universe = collectUniverse(REPO_ROOT)
    expect(universe.get('touching_holes_through')?.origins ?? []).toContain('PushPullError::TouchingHolesThrough')
    expect(describedErrorCodes()).toContain('TouchingHolesThrough')
  })
})
