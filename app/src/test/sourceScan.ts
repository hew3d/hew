/**
 * Reading checked-in Rust and TypeScript sources as text, for the tests that
 * derive an inventory from them (`kernelErrors.test.ts`, the refusal ledger).
 * Test-only code: the app never imports it.
 */

export interface Scan {
  /** The source with comments blanked. Same length, newlines kept. */
  code: string
  /** `code` with the contents of string and character literals blanked too,
   *  so that braces and keywords inside them are not read as structure. */
  mask: string
}

type Language = 'rust' | 'ts'

/**
 * Blanks comments (and, in `mask`, literal contents). A quote that is not
 * closed where its language requires one to be (a TypeScript string on its
 * own line, a Rust lifetime) is read as an ordinary character.
 */
export function scan(source: string, language: Language): Scan {
  const code = source.split('')
  const mask = source.split('')
  const blank = (out: string[], from: number, to: number): void => {
    for (let k = from; k < to; k++) if (out[k] !== '\n') out[k] = ' '
  }
  /** The index of the closing quote, or -1. */
  const closing = (from: number, quote: string, oneLine: boolean): number => {
    for (let k = from; k < source.length; k++) {
      if (source[k] === '\\') k++
      else if (source[k] === quote) return k
      else if (oneLine && source[k] === '\n') return -1
    }
    return -1
  }

  let i = 0
  while (i < source.length) {
    const c = source[i]
    if (c === '/' && source[i + 1] === '/') {
      const end = source.indexOf('\n', i)
      const to = end < 0 ? source.length : end
      blank(code, i, to)
      blank(mask, i, to)
      i = to
    } else if (c === '/' && source[i + 1] === '*') {
      // Rust block comments nest; TypeScript's do not.
      let depth = 1
      let k = i + 2
      while (k < source.length && depth > 0) {
        if (source[k] === '*' && source[k + 1] === '/') {
          depth--
          k += 2
        } else if (language === 'rust' && source[k] === '/' && source[k + 1] === '*') {
          depth++
          k += 2
        } else k++
      }
      blank(code, i, k)
      blank(mask, i, k)
      i = k
    } else if (language === 'rust' && c === 'r' && /^r#*"/.test(source.slice(i, i + 8)) && !/\w/.test(source[i - 1] ?? '')) {
      const open = /^r(#*)"/.exec(source.slice(i, i + 8)) as RegExpExecArray
      const start = i + open[0].length
      const end = source.indexOf(`"${open[1]}`, start)
      const to = end < 0 ? source.length : end
      blank(mask, start, to)
      i = to + 1 + open[1].length
    } else if (language === 'rust' && c === "'") {
      const literal = /^'(\\[^']+|[^\\'\n])'/.exec(source.slice(i, i + 14))
      if (literal === null) i++
      else {
        blank(mask, i + 1, i + literal[0].length - 1)
        i += literal[0].length
      }
    } else if (c === '"' || (language === 'ts' && (c === "'" || c === '`'))) {
      const end = closing(i + 1, c, language === 'ts' && c !== '`')
      if (end < 0) i++
      else {
        blank(mask, i + 1, end)
        i = end + 1
      }
    } else i++
  }
  return { code: code.join(''), mask: mask.join('') }
}

/**
 * The index of the bracket that closes the one at `open` in a `mask`, or -1.
 */
export function matchingBracket(mask: string, open: number): number {
  let depth = 0
  for (let i = open; i < mask.length; i++) {
    const c = mask[i]
    if (c === '(' || c === '{' || c === '[') depth++
    else if (c === ')' || c === '}' || c === ']') {
      depth--
      if (depth === 0) return i
    }
  }
  return -1
}

/**
 * The body of the first block whose header matches `header` (which must end
 * at the opening brace), as offsets into the scanned source; null if absent.
 */
export function findBlock(mask: string, header: RegExp): { start: number; end: number } | null {
  const m = header.exec(mask)
  if (m === null) return null
  const open = m.index + m[0].length - 1
  const end = matchingBracket(mask, open)
  return end < 0 ? null : { start: open + 1, end }
}

/** A Rust source without its `#[cfg(test)] mod … { … }` blocks and comments. */
export function productionRust(source: string): Scan {
  let { code, mask } = scan(source, 'rust')
  const header = /#\[cfg\(test\)\]\s*(?:#\[[^\]]*\]\s*)*(?:pub(?:\([^)]*\))?\s+)?mod\s+\w+\s*\{/
  for (;;) {
    const m = header.exec(mask)
    if (m === null) return { code, mask }
    const end = matchingBracket(mask, m.index + m[0].length - 1)
    const to = end < 0 ? mask.length : end + 1
    const cut = (s: string): string => s.slice(0, m.index) + s.slice(m.index, to).replace(/[^\n]/g, ' ') + s.slice(to)
    code = cut(code)
    mask = cut(mask)
  }
}

/**
 * Splits a Rust item list (an enum body, a match arm list, …) at top-level
 * commas only — commas nested inside `()`/`{}`/`[]` (a struct variant's
 * fields, a tuple variant's payload type) don't count as separators.
 */
export function splitTopLevel(body: string): string[] {
  const chunks: string[] = []
  let depth = 0
  let cur = ''
  for (const ch of body) {
    if (ch === '(' || ch === '{' || ch === '[') depth++
    else if (ch === ')' || ch === '}' || ch === ']') depth--
    if (ch === ',' && depth === 0) {
      chunks.push(cur)
      cur = ''
    } else {
      cur += ch
    }
  }
  if (cur.trim() !== '') chunks.push(cur)
  return chunks
}

/** The items of a `pub enum <enumName> { … }`: each variant with its payload. */
export function enumItems(source: string, enumName: string): { name: string; text: string }[] {
  const { code, mask } = scan(source, 'rust')
  const body = findBlock(mask, new RegExp(`pub enum ${enumName}\\b[^{]*\\{`))
  if (body === null) {
    throw new Error(`enum ${enumName} not found — has it been renamed or moved? Update the enum list that names it.`)
  }
  return splitTopLevel(code.slice(body.start, body.end))
    .map((c) => c.replace(/^(\s*#\[[^\]]*\])+/, '').trim())
    .filter((c) => c.length > 0)
    .map((text) => {
      const vm = /^([A-Za-z][A-Za-z0-9_]*)/.exec(text)
      if (vm === null) throw new Error(`couldn't parse a variant name from "${text}" in enum ${enumName}`)
      return { name: vm[1], text }
    })
}

/**
 * Every variant identifier of a `pub enum <enumName> { … }` block in
 * `source` — unit, tuple and struct variants alike.
 */
export function extractEnumVariants(source: string, enumName: string): string[] {
  return enumItems(source, enumName).map((v) => v.name)
}

/** The body of `doc_err` in `crates/wasm-api/src/lib.rs`, comments removed. */
export function docErrBody(libRs: string): string {
  const { code, mask } = scan(libRs, 'rust')
  const body = findBlock(mask, /fn doc_err\([^{]*\{/)
  if (body === null) {
    throw new Error('doc_err not found — has it been renamed or moved? Update its readers in app/src/test/.')
  }
  return code.slice(body.start, body.end)
}

/**
 * The `DocumentError` variants that delegate their CODE to an inner typed
 * error, read from `doc_err`'s own match arms. `Op`'s arms both surface as
 * the one outer name. The `_ => api_err(&e, &e)` fallback names none.
 */
export function extractDocErrDelegators(libRs: string): string[] {
  const delegators = new Set<string>()
  for (const m of docErrBody(libRs).matchAll(/DocumentError::([A-Za-z_][A-Za-z0-9_]*)\(/g)) delegators.add(m[1])
  return [...delegators]
}

/**
 * The codes the app itself puts through the "CODE: copy" toast convention
 * with no kernel enum behind them.
 */
export const APP_ERROR_CODES = [
  'EnterRefused',
  'ImageUnusable',
  'InvalidSelection',
  'LockEndOn',
  'NestedComponentInContext',
  'NotInPlane',
  'OrbitDuringWalkthrough',
  'PaintNeedsSolid',
  'RegionNotPushable',
  'RegionSliver',
  'RetypeEnded',
  'RotateStartOnAxis',
  'SameBasePoint',
  'TypedValueUnused',
  'TypedZeroDistance',
  'UnsupportedFileType',
] as const

/**
 * The leaf error enums whose variants are boundary codes with copy in
 * `kernelErrors.ts`, each with the source that declares it. A new enum a
 * `doc_err` arm delegates to is added here.
 */
export const KERNEL_LEAF_ENUMS: ReadonlyArray<readonly [name: string, path: string]> = [
  ['SketchError', 'crates/kernel/src/sketch.rs'],
  ['ExtrudeError', 'crates/kernel/src/ops.rs'],
  ['FollowMeError', 'crates/kernel/src/ops.rs'],
  ['PushPullError', 'crates/kernel/src/ops.rs'],
  ['StickyError', 'crates/kernel/src/ops.rs'],
  ['BooleanError', 'crates/kernel/src/ops.rs'],
  ['SliceError', 'crates/kernel/src/ops.rs'],
  ['TransformError', 'crates/kernel/src/transform.rs'],
  ['MathError', 'crates/kernel/src/math.rs'],
  ['LoadError', 'crates/kernel/src/serialize.rs'],
  ['RepairError', 'crates/kernel/src/repair.rs'],
  ['ShapeError', 'crates/kernel/src/shape_error.rs'],
  ['BlendError', 'crates/kernel/src/blend/error.rs'],
]
