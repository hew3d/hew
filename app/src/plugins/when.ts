/* oxlint-disable lingui/no-unlocalized-strings -- the names of the `when` language, and reasons an author reads; plugin text stays out of the catalogs. */
/**
 * The `when` clause of a contributed action: parsing and evaluation.
 *
 * The grammar, the typing rules, the identifiers and the cases are
 * `crates/plugin-manifest/tests/golden/when-cases.json`. The manifest crate
 * parses and type checks the same language when it reads a manifest and
 * never evaluates it; only this module does. The two accept and refuse the
 * same clauses.
 *
 * Pure: the caller builds the {@link WhenContext}, one for each window.
 */

/** What a clause can see. */
export interface WhenContext {
  selection: { count: number; kind: string; kinds: readonly string[] }
  /** `depth` counts open session frames and in-context entries; `kind` is
   * `root` at depth 0, else the kind of the innermost frame. */
  context: { depth: number; kind: string }
  /** `active` is the tool's name, empty when there is none. */
  tool: { active: string }
  document: { saved: boolean }
  /** `desktop`, `web` or `shop`. */
  platform: string
}

/** The static type of an operand; a `set` is usable only after `in`. */
export type WhenType = 'number' | 'string' | 'boolean' | 'set'

type Scalar = number | string | boolean

type Identifier =
  | { type: 'number'; read: (ctx: WhenContext) => number }
  | { type: 'string'; read: (ctx: WhenContext) => string }
  | { type: 'boolean'; read: (ctx: WhenContext) => boolean }
  | { type: 'set'; read: (ctx: WhenContext) => readonly string[] }

/** The names a clause may read. Identifiers may be added later (here and in
 * the manifest crate's `when.rs`); none is ever removed. A Map, so that a
 * word such as `constructor` is not a name. */
export const WHEN_IDENTIFIERS: ReadonlyMap<string, Identifier> = new Map<string, Identifier>([
  ['selection.count', { type: 'number', read: (c) => c.selection.count }],
  ['selection.kind', { type: 'string', read: (c) => c.selection.kind }],
  ['selection.kinds', { type: 'set', read: (c) => c.selection.kinds }],
  ['context.depth', { type: 'number', read: (c) => c.context.depth }],
  ['context.kind', { type: 'string', read: (c) => c.context.kind }],
  ['tool.active', { type: 'string', read: (c) => c.tool.active }],
  ['document.saved', { type: 'boolean', read: (c) => c.document.saved }],
  ['platform', { type: 'string', read: (c) => c.platform }],
])

/** A value that is not a set: a literal, or an identifier's reading. */
interface Operand {
  type: Exclude<WhenType, 'set'>
  read: (ctx: WhenContext) => Scalar
}

/** A parsed, well-typed clause. */
export type WhenExpr =
  | { op: 'or' | 'and'; terms: readonly WhenExpr[] }
  | { op: 'not'; term: WhenExpr }
  | { op: 'value'; value: Operand }
  | { op: 'eq' | 'ne'; left: Operand; right: Operand }
  | { op: 'in'; needle: Operand; set: (ctx: WhenContext) => readonly string[] }

export type WhenParse = { ok: true; expr: WhenExpr } | { ok: false; why: string }

/** The longest clause, in bytes of UTF-8 (the manifest crate's
 * `MAX_WHEN_BYTES`). */
const MAX_WHEN_BYTES = 512

type Symbol_ = '||' | '&&' | '==' | '!=' | '!' | '(' | ')' | '[' | ']' | ','

/** Operators and brackets, each longer one ahead of its prefix. */
const SYMBOLS: readonly Symbol_[] = ['||', '&&', '==', '!=', '!', '(', ')', '[', ']', ',']

type Token =
  | { t: Symbol_ | 'in' }
  | { t: 'text'; value: string }
  | { t: 'literal'; value: number | boolean }
  | { t: 'name'; name: string; id: Identifier }

class WhenError extends Error {}

function fail(why: string): never {
  throw new WhenError(why)
}

const NUMBER = /-?[0-9]*/y
const WORD = /[A-Za-z_][A-Za-z0-9_.]*/y

function matchAt(pattern: RegExp, source: string, at: number): string | null {
  pattern.lastIndex = at
  return pattern.exec(source)?.[0] ?? null
}

/** The string whose opening quote is at `start`, and the index after it. */
function lexString(source: string, start: number): { value: string; end: number } {
  const quote = source[start]
  let value = ''
  for (let i = start + 1; i < source.length; i++) {
    let c = source[i]
    if (c === quote) return { value, end: i + 1 }
    if (c === '\\') {
      c = source[++i]
      if (c !== '\\' && c !== "'" && c !== '"') fail('a string holds an escape other than \\\\, \\\' and \\"')
    }
    value += c
  }
  return fail('a string is not closed')
}

/** The tokens of a clause. Space and tab separate them. */
function lex(source: string): Token[] {
  const tokens: Token[] = []
  let at = 0
  while (at < source.length) {
    const c = source[at]
    if (c === ' ' || c === '\t') {
      at++
      continue
    }
    const symbol = SYMBOLS.find((s) => source.startsWith(s, at))
    if (symbol !== undefined) {
      tokens.push({ t: symbol })
      at += symbol.length
    } else if (c === "'" || c === '"') {
      const { value, end } = lexString(source, at)
      tokens.push({ t: 'text', value })
      at = end
    } else if (c === '-' || (c >= '0' && c <= '9')) {
      const number = matchAt(NUMBER, source, at) ?? ''
      const digits = number.length - (c === '-' ? 1 : 0)
      if (digits < 1 || digits > 9) fail('a number has 1 to 9 digits')
      tokens.push({ t: 'literal', value: Number(number) })
      at += number.length
    } else {
      const word = matchAt(WORD, source, at)
      if (word === null) fail(`${JSON.stringify(String.fromCodePoint(source.codePointAt(at)!))} is not part of its language`)
      if (word === 'in') tokens.push({ t: 'in' })
      else if (word === 'true' || word === 'false') tokens.push({ t: 'literal', value: word === 'true' })
      else {
        const id = WHEN_IDENTIFIERS.get(word)
        if (id === undefined) fail(`"${word}" is not a name it can use`)
        tokens.push({ t: 'name', name: word, id })
      }
      at += word.length
    }
  }
  return tokens
}

const TYPE_NAMES: Record<WhenType, string> = {
  number: 'a number',
  string: 'a string',
  boolean: 'true or false',
  set: 'a set',
}

/** An operand as written, before it is known whether a set may stand here. */
type Written = Operand | { type: 'set'; read: (ctx: WhenContext) => readonly string[] }

function literal(value: Scalar): Operand {
  return { type: typeof value as Operand['type'], read: () => value }
}

/** Recursive descent over the grammar. The byte cap bounds its depth. */
class Parser {
  private at = 0
  private readonly tokens: readonly Token[]

  constructor(tokens: readonly Token[]) {
    this.tokens = tokens
  }

  whole(): WhenExpr {
    const expr = this.or()
    const left = this.tokens[this.at]?.t
    if (left === undefined) return expr
    if (left === '==' || left === '!=' || left === 'in') fail('a comparison cannot follow another comparison or a bracket')
    return fail(left === ')' ? 'a ")" has no "(" before it' : 'an operator is missing')
  }

  private eat(t: Token['t']): boolean {
    if (this.tokens[this.at]?.t !== t) return false
    this.at++
    return true
  }

  private or(): WhenExpr {
    const first = this.and()
    const terms = [first]
    while (this.eat('||')) terms.push(this.and())
    return terms.length === 1 ? first : { op: 'or', terms }
  }

  private and(): WhenExpr {
    const first = this.unary()
    const terms = [first]
    while (this.eat('&&')) terms.push(this.unary())
    return terms.length === 1 ? first : { op: 'and', terms }
  }

  private unary(): WhenExpr {
    if (this.eat('!')) return { op: 'not', term: this.unary() }
    if (!this.eat('(')) return this.compare()
    const inner = this.or()
    if (!this.eat(')')) fail('a "(" is not closed')
    return inner
  }

  private compare(): WhenExpr {
    const left = this.operand()
    const op = this.eat('==') ? 'eq' : this.eat('!=') ? 'ne' : null
    if (op !== null) {
      const right = this.operand()
      if (left.type === 'set' || right.type === 'set') fail('a set cannot be compared; use "in"')
      if (left.type !== right.type) fail(`it compares ${TYPE_NAMES[left.type]} with ${TYPE_NAMES[right.type]}`)
      return { op, left, right }
    }
    if (this.eat('in')) {
      if (left.type !== 'string') fail(`"in" needs a string on its left, not ${TYPE_NAMES[left.type]}`)
      return { op: 'in', needle: left, set: this.set() }
    }
    if (left.type === 'set') fail('a set can only be on the right of "in"')
    return { op: 'value', value: left }
  }

  private operand(): Written {
    const token = this.tokens[this.at++]
    if (token?.t === 'text' || token?.t === 'literal') return literal(token.value)
    if (token?.t === 'name') return token.id
    return fail('a value is missing')
  }

  /** The right of `in`: a list of string literals, or a set's name. */
  private set(): (ctx: WhenContext) => readonly string[] {
    const token = this.tokens[this.at++]
    if (token?.t === 'name' && token.id.type === 'set') return token.id.read
    if (token?.t !== '[') fail('"in" needs a list or a set on its right')
    const items: string[] = []
    if (this.eat(']')) return () => items
    for (;;) {
      const item = this.tokens[this.at++]
      if (item?.t !== 'text') fail('a list holds quoted strings only')
      items.push(item.value)
      if (this.eat(']')) return () => items
      if (!this.eat(',')) fail('a list needs "," or "]" after each string')
    }
  }
}

/** Parses and type checks a clause. Never throws. */
export function parseWhen(source: string): WhenParse {
  // A UTF-16 unit is at least one byte, so a long source is not encoded.
  if (source.length > MAX_WHEN_BYTES || new TextEncoder().encode(source).length > MAX_WHEN_BYTES) {
    return { ok: false, why: `it is longer than ${MAX_WHEN_BYTES} bytes` }
  }
  try {
    const tokens = lex(source)
    if (tokens.length === 0) return { ok: false, why: 'it is empty' }
    return { ok: true, expr: new Parser(tokens).whole() }
  } catch (error) {
    if (error instanceof WhenError) return { ok: false, why: error.message }
    throw error
  }
}

/** Whether a parsed clause holds. A bare value holds when it is a non-zero
 * number, a non-empty string or `true`. */
export function evaluateWhen(expr: WhenExpr, ctx: WhenContext): boolean {
  switch (expr.op) {
    case 'or':
      return expr.terms.some((t) => evaluateWhen(t, ctx))
    case 'and':
      return expr.terms.every((t) => evaluateWhen(t, ctx))
    case 'not':
      return !evaluateWhen(expr.term, ctx)
    case 'value':
      return Boolean(expr.value.read(ctx))
    case 'eq':
      return expr.left.read(ctx) === expr.right.read(ctx)
    case 'ne':
      return expr.left.read(ctx) !== expr.right.read(ctx)
    case 'in':
      return expr.set(ctx).includes(expr.needle.read(ctx) as string)
  }
}

const NODE_KINDS: ReadonlySet<string> = new Set(['object', 'group', 'instance', 'sketch'])

/**
 * The `selection.*` values, from the kinds of the selection mirror's entries.
 * The caller passes the mirror as the app sends it (`uiSelectionJson`, which
 * leaves drafting selections out), less an entry that names the innermost
 * open session frame's own node, so the values match `hew.selection.get`.
 * Shop has no mirror and passes none.
 */
export function deriveSelection(entries: readonly string[]): WhenContext['selection'] {
  const kinds = [...new Set(entries)].sort()
  const nodes = kinds.filter((k) => NODE_KINDS.has(k))
  const kind = nodes.length === 0 ? 'none' : kinds.length === 1 ? nodes[0] : 'mixed'
  return { count: entries.length, kind, kinds }
}
