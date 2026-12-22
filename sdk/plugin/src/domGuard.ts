/**
 * Keeps three things out of a plugin window's document, by whatever route the
 * page tries at run time: a `<link>` that is not a stylesheet (a resource
 * hint connects the moment it is inserted, before any policy sees a request),
 * a frame of any kind (`iframe`, `frame`, `frameset`, `object`, `embed`; a
 * child document runs no boot script), and a `<meta http-equiv>` (a refresh
 * navigates). The boot script runs this in a window's frame before any page
 * script.
 *
 * Two lines stand one behind the other, so a way in needs a hole in both.
 *
 * No such element is made:
 *
 *  - `createElement`, `createElementNS`, `createDocument` and
 *    `customElements.define` make no frame element;
 *  - every call that sets an attribute refuses a `<link>` another `rel`, a
 *    `<meta>` an `http-equiv`, and a frame element anything;
 *  - markup that names one is parsed in a new document that loads nothing,
 *    cleaned, and only then moved in. Behind that, where the engine has
 *    Trusted Types, the frame's policy gives every string that becomes markup
 *    to the one `default` policy, made here, which cleans it again without
 *    knowing where it will be parsed;
 *  - the calls that make nodes of a string past that policy (`setHTML` and its
 *    family, the streaming forms, `Document.parseHTMLUnsafe`,
 *    `XSLTProcessor`) are removed.
 *
 * And none is put anywhere: every call that inserts a node looks through what
 * it is given first, and refuses it whole.
 *
 * Behind both, a `MutationObserver` on the document and on every shadow root
 * takes out what got in all the same and tells the host, which closes the
 * window. It is the only thing that sees `select[i] = option`, which the
 * engine handles with no function to replace.
 *
 * Rules for a change here:
 *
 *  - Fail closed. No check catches an exception and goes on: a page can make
 *    any call run out of stack, and so choose where one is thrown.
 *  - The page shares this realm and runs after this: everything used later is
 *    taken now, a wrapper never hands the page an original, an argument is
 *    read once and before anything is checked, and no array method, iterator or index assignment that a page
 *    could have put a setter behind runs.
 *  - Markup is let past the policy only for one engine call, into a document
 *    made for it, which no page code has seen or runs in.
 */

const HTML_NS = 'http://www.w3.org/1999/xhtml'
/** The element a refused frame element is made as. */
export const REMOVED = 'hew-removed'
/** Lines written to the console at most. */
const LINES = 50

type Fn = (...args: never[]) => unknown

/** A start tag this guard cares about, anywhere in markup (with or without a
 *  prefix, for XML). A parser makes such an element only from these
 *  characters, or from an entity a DTD declares (`DECLARES`). */
const NAMED = /<(?:[^\t\n\f\r /<>]*:)?(?:link|iframe|frame|frameset|fencedframe|portal|object|embed|meta)(?![^\t\n\f\r />])/i
/** The attribute a parser makes a shadow root for. */
const ROOTED = /shadowrootmode/i
const DECLARES = /<!(?:ENTITY|ATTLIST)/i
const TEMPLATE = /<(?:[^\t\n\f\r /<>]*:)?template/i
/** What a walk stops at: the elements above, and templates for their content. */
const STOPS = 'link,meta,iframe,frame,frameset,object,embed,fencedframe,portal,template'

export interface DomGuard {
  /** What could not be guarded; a window with any does not start. */
  failed: string[]
  /** Parses the window's own page as it is written, in a document that loads
   *  nothing. The caller cleans it. */
  parsePage(html: string): Document
  /** Removes what may not be in `root`, template contents included. */
  scrub(root: Document | DocumentFragment | Element): void
  /** Watches a shadow root as the document is watched. */
  watch(root: Node): void
}

/** `report` is told the name of a forbidden element that got into the
 *  document past everything else. */
export function guardDom(w: Window & typeof globalThis, report?: (name: string) => void): DomGuard {
  'use strict'
  const O = w.Object
  const D = w.document
  const apply = w.Reflect.apply
  const ownKeys = w.Reflect.ownKeys
  const gopd = O.getOwnPropertyDescriptor
  const define = O.defineProperty
  const Str = w.String
  const DomError = w.DOMException
  const Weak = w.WeakMap
  const failed: string[] = []

  const proto = (name: string): object | undefined => (w as unknown as Record<string, { prototype?: object } | undefined>)[name]?.prototype
  /** `name` of `owner`, or of what it inherits from, as it is now, to be
   *  called with `apply`. */
  const taken = <T = Fn>(owner: object | undefined, name: string, part: 'value' | 'get' | 'set' = 'value'): T | undefined => {
    let d: PropertyDescriptor | undefined
    for (let o: object | null = owner ?? null; o !== null && d === undefined; o = O.getPrototypeOf(o) as object | null) d = gopd(o, name)
    const f = d?.[part]
    return typeof f === 'function' ? (f as T) : undefined
  }
  const call = (f: unknown, self: unknown, args: unknown[]): any => apply(f as (...a: unknown[]) => unknown, self, args)

  const Node_ = proto('Node') as object
  const Element_ = proto('Element') as object
  const Document_ = proto('Document') as object
  const Fragment_ = proto('DocumentFragment') as object

  const exec = w.RegExp.prototype.exec
  const trim = w.String.prototype.trim
  const lower = w.String.prototype.toLowerCase
  const indexOf = w.String.prototype.indexOf
  const slice = w.String.prototype.slice
  const low = (s: string): string => call(lower, s, []) as string
  const has = (re: RegExp, s: string): boolean => call(exec, re, [s]) !== null
  /** Markup an HTML parser could make a forbidden element or a root of. */
  const suspect = (s: string): boolean => has(NAMED, s) || has(ROOTED, s)

  const nodeType = taken(Node_, 'nodeType', 'get')
  const ownerDocument = taken(Node_, 'ownerDocument', 'get')
  const parentNode = taken(Node_, 'parentNode', 'get')
  const firstChild = taken(Node_, 'firstChild', 'get')
  const nextSibling = taken(Node_, 'nextSibling', 'get')
  const appendChild = taken(Node_, 'appendChild')
  const insertBefore = taken(Node_, 'insertBefore')
  const removeChild = taken(Node_, 'removeChild')
  const localName = taken(Element_, 'localName', 'get')
  const prefixOf = taken(Element_, 'prefix', 'get')
  const namespaceURI = taken(Element_, 'namespaceURI', 'get')
  // By namespace and local name, as the engine reads them: `getAttribute`
  // answers for any attribute whose whole name matches.
  const getAttributeNS = taken(Element_, 'getAttributeNS')
  const removeAttribute = taken(Element_, 'removeAttribute')
  const setAttribute = taken(Element_, 'setAttribute')
  const queryElement = taken(Element_, 'querySelectorAll')
  const queryDocument = taken(Document_, 'querySelectorAll')
  const queryFragment = taken(Fragment_, 'querySelectorAll')
  const fillElement = taken(Element_, 'replaceChildren')
  const fillFragment = taken(Fragment_, 'replaceChildren')
  const listLength = taken(proto('NodeList'), 'length', 'get')
  const attrName = taken(proto('Attr'), 'localName', 'get') ?? taken(Node_, 'localName', 'get')
  const attrNS = taken(proto('Attr'), 'namespaceURI', 'get') ?? taken(Node_, 'namespaceURI', 'get')
  const attrValue = taken(proto('Attr'), 'value', 'get')
  const attrOwner = taken(proto('Attr'), 'ownerElement', 'get')
  const templateContent = taken(proto('HTMLTemplateElement'), 'content', 'get')
  const createElementOf = taken(Document_, 'createElement')
  const createElementNSOf = taken(Document_, 'createElementNS')
  const createFragmentOf = taken(Document_, 'createDocumentFragment')
  const createRangeOf = taken(Document_, 'createRange')
  const createWalkerOf = taken(Document_, 'createTreeWalker')
  const adoptNode = taken(Document_, 'adoptNode')
  const bodyOf = taken(Document_, 'body', 'get')
  const nextNode = taken(proto('TreeWalker'), 'nextNode')
  const selectContents = taken(proto('Range'), 'selectNodeContents')
  const rangeStart = taken(proto('Range'), 'startContainer', 'get')
  const contextual = taken(proto('Range'), 'createContextualFragment')
  const parseFromString = taken(proto('DOMParser'), 'parseFromString')
  const innerHTMLSet = taken(Element_, 'innerHTML', 'set')
  const innerHTMLGet = taken(Element_, 'innerHTML', 'get')
  const implementation = D.implementation
  const htmlDocument = taken(proto('DOMImplementation'), 'createHTMLDocument')
  const xmlDocument = taken(proto('DOMImplementation'), 'createDocument')
  const weakGet = w.WeakMap.prototype.get
  const weakSet = w.WeakMap.prototype.set
  const weakHas = w.WeakMap.prototype.has
  const warn = w.console.warn
  const console_ = w.console
  const Observer = w.MutationObserver
  const observe = w.MutationObserver.prototype.observe
  const Parser = w.DOMParser
  const TypeErr = w.TypeError
  const needed: Record<string, unknown> = {
    nodeType, ownerDocument, parentNode, firstChild, nextSibling, appendChild, insertBefore, removeChild,
    localName, prefixOf, namespaceURI, getAttributeNS, removeAttribute, setAttribute, queryElement, queryDocument, queryFragment,
    fillElement, fillFragment, listLength, attrName, attrNS, attrValue, attrOwner, templateContent, createElementOf,
    createElementNSOf, createFragmentOf, createRangeOf, createWalkerOf, adoptNode, bodyOf, nextNode, selectContents, rangeStart, contextual,
    parseFromString, innerHTMLSet, innerHTMLGet, htmlDocument, xmlDocument,
  }
  for (const name of O.keys(needed)) if (needed[name] === undefined) failed.push(name)

  // ------------------------------------------------------------- the rules
  const framing = (name: string): boolean =>
    name === 'iframe' || name === 'frame' || name === 'frameset' || name === 'object' || name === 'embed' || name === 'fencedframe' || name === 'portal'

  const reported = new Weak<object, true>()
  let lines = 0
  const say = (about: object, name: string): void => {
    if (call(weakHas, reported, [about]) === true) return
    call(weakSet, reported, [about, true])
    if (lines >= LINES) return
    lines++
    const why =
      name === 'link'
        ? 'a <link>: a plugin window allows only rel="stylesheet"'
        : name === 'meta'
          ? 'a <meta http-equiv>: a plugin window allows none'
          : name === 'write'
            ? 'a write to the document: write, writeln and open do nothing in a plugin window'
            : name === 'paste'
              ? 'the markup of a paste, and pasted its text: it held a frame, a <link> or a <meta http-equiv>'
              : name === 'markup'
                ? 'markup that could not be made safe: it named a frame, a <link> or a <meta> inside a comment, a style or an attribute'
                : `an <${name}>: a plugin window has no frames`
    call(warn, console_, [`Hew removed ${why}.`])
  }

  /** The element's local name where it is an HTML element, else ''. Throws
   *  for what is no element, as the engine's own calls do. */
  const htmlName = (el: unknown): string => (call(namespaceURI, el, []) === HTML_NS ? (call(localName, el, []) as string) : '')
  const detach = (node: unknown): void => {
    const parent = call(parentNode, node, [])
    if (parent !== null) call(removeChild, parent, [node])
  }
  /** The name `el` may not be in a document as, or ''. */
  const banned = (el: unknown): string => {
    const name = htmlName(el)
    if (framing(name)) return name
    if (name === 'link') return call(getAttributeNS, el, [null, 'rel']) === 'stylesheet' ? '' : name
    if (name === 'meta') return call(getAttributeNS, el, [null, 'http-equiv']) === null ? '' : name
    return ''
  }

  /** Roots still to look through: a list of its own, with no array under it
   *  and no limit to its depth. */
  interface Todo {
    root: unknown
    next: Todo | null
  }
  /** Every element of `root`, at any depth of template contents, that the
   *  selector `STOPS` finds, `root` not included. Stops when `see` says so. */
  const walk = (root: unknown, see: (el: Element, name: string) => boolean): boolean => {
    let todo: Todo | null = { root, next: null }
    while (todo !== null) {
      const at: unknown = todo.root
      todo = todo.next
      const type = call(nodeType, at, []) as number
      const list = call(type === 9 ? queryDocument : type === 11 ? queryFragment : queryElement, at, [STOPS])
      const count = call(listLength, list, []) as number
      for (let i = 0; i < count; i++) {
        const el = list[i] as Element
        if (see(el, banned(el))) return true
        if (htmlName(el) === 'template') todo = { root: call(templateContent, el, []), next: todo }
      }
    }
    return false
  }
  /** The name of the first forbidden element in a node a page has, itself
   *  included, or ''. */
  const dirty = (node: unknown): string => {
    const type = call(nodeType, node, []) as number
    if (type !== 1 && type !== 9 && type !== 11) return ''
    let found = type === 1 ? banned(node) : ''
    if (found !== '') return found
    const see = (_: Element, name: string): boolean => {
      found = name
      return name !== ''
    }
    if (type === 1 && htmlName(node) === 'template') walk(call(templateContent, node, []), see)
    if (found === '') walk(node, see)
    return found
  }
  const scrub = (root: unknown): void => {
    walk(root, (el, name) => {
      if (name !== '') {
        say(el, name)
        detach(el)
      } else if (htmlName(el) === 'template') call(removeAttribute, el, ['shadowrootmode'])
      return false
    })
  }

  // ------------------------------------------------------------- backstop
  const recordType = taken(proto('MutationRecord'), 'type', 'get')
  const recordTarget = taken(proto('MutationRecord'), 'target', 'get')
  const recordAdded = taken(proto('MutationRecord'), 'addedNodes', 'get')
  const recordOld = taken(proto('MutationRecord'), 'oldValue', 'get')
  const recordAttr = taken(proto('MutationRecord'), 'attributeName', 'get')
  /** Takes out a forbidden element that is there. A `<link>` with no `rel`
   *  asks for nothing: it goes quietly. */
  const evict = (el: Element, name: string): void => {
    const rel = name === 'link' ? (call(getAttributeNS, el, [null, 'rel']) as string | null) : 'x'
    say(el, name)
    detach(el)
    if (rel !== null && call(trim, rel, []) !== '') report?.(name)
  }
  const see = (el: Element, name: string): boolean => {
    if (name !== '') evict(el, name)
    return false
  }
  const sweep = (root: Node, records: MutationRecord[]): void => {
    try {
      // What came and went within one turn is only in the records.
      for (let i = 0; i < records.length; i++) {
        const target = call(recordTarget, records[i], []) as Element
        if (call(recordType, records[i], []) === 'attributes') {
          const name = htmlName(target)
          const old = call(recordOld, records[i], []) as string | null
          const attr = call(recordAttr, records[i], []) as string
          if (old !== null && ((name === 'link' && attr === 'rel' && old !== 'stylesheet' && call(trim, old, []) !== '') || (name === 'meta' && attr === 'http-equiv'))) report?.(name)
          see(target, banned(target))
          continue
        }
        const added = call(recordAdded, records[i], [])
        const count = call(listLength, added, []) as number
        for (let j = 0; j < count; j++) {
          if (call(nodeType, added[j], []) !== 1) continue
          see(added[j], banned(added[j]))
          walk(added[j], see)
        }
      }
      walk(root, see)
    } catch {
      report?.('unknown')
    }
  }
  /** The attributes watched, as a list the engine reads without the array
   *  iterator, which a page can replace. */
  const watched = {
    [w.Symbol.iterator]: () => {
      let i = 0
      return { __proto__: null, next: () => ({ __proto__: null, done: i === 2, value: i++ === 0 ? 'rel' : 'http-equiv' }) }
    },
  }
  // No prototype: a page could add an option there that makes the call throw.
  const options = { __proto__: null, childList: true, subtree: true, attributes: true, attributeOldValue: true, attributeFilter: watched }
  const watch = (root: Node): void => {
    call(observe, new Observer((records) => sweep(root, records)), [root, options])
  }

  // -------------------------------------------------------------- parsing
  /** The one string the policy lets through now, or null. */
  let letting: string | null = null
  /** Calls the engine's `parse` on `html` with the policy out of its way.
   *  Only into a document nothing of the page's has seen: no script, custom
   *  element or listener is there to run meanwhile. */
  const letThrough = (parse: unknown, self: unknown, args: unknown[], html: string): any => {
    letting = html
    try {
      return call(parse, self, args)
    } finally {
      letting = null
    }
  }
  const newHtml = (): unknown => call(htmlDocument, implementation, [''])
  const newParser = (): unknown => new Parser()
  /** An HTML document makes `a` of `A`; an XML one keeps it. */
  const isXml = (doc: unknown): boolean => call(localName, call(createElementOf, doc, ['A']), []) !== 'a'
  const documentOf = (node: unknown): unknown => (call(nodeType, node, []) === 9 ? node : call(ownerDocument, node, []))

  /**
   * `s` with no start tag of a forbidden element anywhere in its text, not in
   * a comment, a style or an attribute either: so it is safe wherever it is
   * parsed, which nothing here knows. Harmless `<link>`s and `<meta>`s go too.
   * `whole` reads it as a page and gives its body. `lost` is told whether
   * anything that asks for something went.
   */
  const strict = (s: string, whole?: boolean, lost?: () => void): string => {
    if (!suspect(s) && !has(DECLARES, s)) return s
    let root: unknown
    let from: unknown
    if (whole === true) {
      root = letThrough(parseFromString, newParser(), [s, 'text/html'], s)
      from = call(bodyOf, root, [])
      if (from === null) return ''
    } else {
      from = call(createElementOf, newHtml(), ['template'])
      letThrough(innerHTMLSet, from, [s], s)
      root = call(templateContent, from, [])
    }
    const uncomment = (at: unknown): void => {
      const walker = call(createWalkerOf, documentOf(at), [at, 0xc0])
      for (let node = call(nextNode, walker, []); node !== null; ) {
        const next = call(nextNode, walker, [])
        detach(node)
        node = next
      }
    }
    uncomment(root)
    walk(root, (el, name) => {
      const local = htmlName(el)
      if (local === 'template') {
        call(removeAttribute, el, ['shadowrootmode'])
        uncomment(call(templateContent, el, []))
        return false
      }
      if (name === '' && local !== 'link' && local !== 'meta') return false
      if (name !== '') {
        // What a program writes in front of its clipboard markup.
        const said = name === 'meta' ? (call(getAttributeNS, el, [null, 'http-equiv']) as string) : ''
        if (low(said) !== 'content-type') {
          say(el, name)
          lost?.()
        }
      }
      detach(el)
      return false
    })
    const out = call(innerHTMLGet, from, []) as string
    if (!has(NAMED, out) && !has(DECLARES, out) && !(has(ROOTED, out) && has(TEMPLATE, out))) return out
    say({}, 'markup')
    lost?.()
    return ''
  }

  const types = (w as unknown as { trustedTypes?: { createPolicy(name: string, rules: object): unknown; defaultPolicy?: unknown } }).trustedTypes
  if (types !== undefined) {
    try {
      // No `createParserOptions`: a call that asks for parser options, and
      // each streaming one, then throws. Scripts are the frame policy's
      // `script-src` to judge.
      types.createPolicy('default', {
        createHTML: (s: string) => (letting !== null && s === letting ? s : strict(Str(s))),
        createScript: (s: string) => s,
        createScriptURL: (s: string) => s,
      })
      if (types.defaultPolicy === null) failed.push('trustedTypes')
    } catch {
      failed.push('trustedTypes')
    }
  }
  // The frame's policy holds without its element, which a page could
  // otherwise edit or copy.
  {
    const list = call(queryDocument, D, ['meta[http-equiv]'])
    for (let i = 0; i < (call(listLength, list, []) as number); i++) detach(list[i])
  }

  // ------------------------------------------------------------- wrapping
  /** What this file has put in place: never wrapped twice. */
  const ours = new Weak<object, true>()
  /** Replaces `name` of `owner`, or of whatever it inherits it from (engines
   *  move members between classes), with what `make` gives. */
  const wrap = (start: object | undefined, name: string, part: 'value' | 'set' | 'get', make: (original: Fn) => Fn, required = false): void => {
    let owner: object | null = start ?? null
    let d: PropertyDescriptor | undefined
    for (; owner !== null; owner = O.getPrototypeOf(owner) as object | null) {
      d = gopd(owner, name)
      if (d !== undefined) break
    }
    const original = d?.[part]
    if (owner === null || d === undefined || typeof original !== 'function') {
      if (required) failed.push(name)
      return
    }
    if (call(weakHas, ours, [original]) === true) return
    const next = { configurable: d.configurable, enumerable: d.enumerable } as PropertyDescriptor & Record<string, unknown>
    if (part === 'value') {
      next.value = make(original as Fn)
      call(weakSet, ours, [next.value, true])
      next.writable = d.writable
    } else {
      next.get = d.get
      next.set = d.set
      next[part] = make(original as never) as never
      call(weakSet, ours, [next[part], true])
    }
    try {
      define(owner, name, next)
    } catch {
      failed.push(name)
    }
  }
  /** A method taking `this`, under the wrapped one's own name. */
  const method = (name: string, f: (self: any, args: IArguments) => unknown): Fn =>
    ({
      [name](this: unknown): unknown {
        return f(this, arguments)
      },
    })[name] as Fn
  /** The same arguments, in an array `apply` can take. */
  const copy = (args: IArguments): unknown[] => {
    const out: unknown[] = []
    for (let i = 0; i < args.length; i++) define(out, i, { value: args[i], writable: true, enumerable: true, configurable: true })
    return out
  }
  /** `args` with its `i`th read once, as `value`. */
  const withArg = (args: IArguments, i: number, value: unknown): unknown[] => {
    const out = copy(args)
    out[i] = value
    return out
  }
  const after = (s: string): string => call(slice, s, [(call(indexOf, s, [':']) as number) + 1]) as string

  // --- frame elements are never made
  wrap(
    Document_,
    'createElement',
    'value',
    (original) =>
      method('createElement', (self, args) => {
        if (args.length === 0) return call(original, self, [])
        const name = Str(args[0])
        const made = framing(low(name)) ? null : call(original, self, withArg(args, 0, name))
        if (made !== null && !framing(htmlName(made))) return made
        const el = call(original, self, [REMOVED]) as Element
        say(el, low(name))
        return el
      }),
    true,
  )
  wrap(
    Document_,
    'createElementNS',
    'value',
    (original) =>
      method('createElementNS', (self, args) => {
        if (args.length < 2) return call(original, self, copy(args))
        const ns = args[0] === null || args[0] === undefined ? null : Str(args[0])
        const name = Str(args[1])
        const local = after(name)
        const sent = withArg(args, 1, name)
        sent[0] = ns
        const made = ns === HTML_NS && framing(local) ? null : call(original, self, sent)
        if (made !== null && !framing(htmlName(made))) return made
        const el = call(original, self, [ns, REMOVED]) as Element
        say(el, local)
        return el
      }),
    true,
  )
  wrap(proto('DOMImplementation'), 'createDocument', 'value', (original) =>
    method('createDocument', (self, args) => {
      if (args.length < 2) return call(original, self, copy(args))
      const ns = args[0] === null || args[0] === undefined ? null : Str(args[0])
      const name = args[1] === null ? '' : Str(args[1])
      const sent = withArg(args, 1, ns === HTML_NS && framing(after(name)) ? REMOVED : name)
      sent[0] = ns
      const made = call(original, self, sent)
      scrub(made)
      return made
    }),
  )
  wrap(proto('CustomElementRegistry'), 'define', 'value', (original) =>
    method('define', (self, args) => {
      const options = args[2] as { extends?: unknown } | null | undefined
      const base = options === null || options === undefined ? undefined : options.extends
      if (base === undefined) return call(original, self, [args[0], args[1]])
      const name = Str(base)
      if (framing(low(name))) throw new DomError(`a plugin window has no frames, so no element extends ${name}`, 'NotSupportedError')
      return call(original, self, [args[0], args[1], { extends: name }])
    }),
  )

  // --- no other rel, and no http-equiv
  /** Whether setting `el`'s attribute `name` to `value` is refused; a refused
   *  element leaves the document. A frame element is given nothing at all. */
  const refused = (el: unknown, name: string, value: string): boolean => {
    const tag = htmlName(el)
    const attr = low(name)
    if (tag === 'link' && attr === 'rel') {
      if (value === '' || value === 'stylesheet') return false
    } else if (!(tag === 'meta' && attr === 'http-equiv') && !framing(tag)) return false
    say(el as object, tag)
    detach(el)
    return true
  }
  const guarded = (el: unknown): boolean => {
    const tag = htmlName(el)
    return tag === 'link' || tag === 'meta' || framing(tag)
  }
  wrap(
    Element_,
    'setAttribute',
    'value',
    (original) =>
      method('setAttribute', (self, args) => {
        if (args.length < 2 || !guarded(self)) return call(original, self, copy(args))
        const name = Str(args[0])
        const value = Str(args[1])
        if (refused(self, name, value)) return undefined
        return call(original, self, [name, value])
      }),
    true,
  )
  wrap(
    Element_,
    'setAttributeNS',
    'value',
    (original) =>
      method('setAttributeNS', (self, args) => {
        if (args.length < 3 || !guarded(self)) return call(original, self, copy(args))
        // An object can read as '' too, which is no namespace.
        const ns = args[0] === null || args[0] === undefined ? '' : Str(args[0])
        const name = Str(args[1])
        const value = Str(args[2])
        if (ns === '' && refused(self, name, value)) return undefined
        return call(original, self, [ns, name, value])
      }),
    true,
  )
  wrap(Element_, 'toggleAttribute', 'value', (original) =>
    method('toggleAttribute', (self, args) => {
      if (args.length < 1 || !guarded(self)) return call(original, self, copy(args))
      const name = Str(args[0])
      // A toggle adds the attribute empty: an empty rel asks for nothing.
      if (refused(self, name, '')) return false
      return call(original, self, withArg(args, 0, name))
    }),
  )
  /** An `Attr` given to `el`. Its value cannot change between this read and
   *  the call: only script here could, and none runs. What is no `Attr`
   *  throws here as it would there. */
  const attrRefused = (el: unknown, attr: unknown): boolean =>
    call(attrNS, attr, []) === null && refused(el, call(attrName, attr, []) as string, call(attrValue, attr, []) as string)
  for (const name of ['setAttributeNode', 'setAttributeNodeNS']) {
    wrap(Element_, name, 'value', (original) => method(name, (self, args) => (attrRefused(self, args[0]) ? null : call(original, self, copy(args)))), true)
  }
  /** Which element a `NamedNodeMap` or a `relList` belongs to. */
  const maps = new Weak<object, object>()
  const relLists = new Weak<object, object>()
  wrap(Element_, 'attributes', 'get', (original) =>
    method('attributes', (self) => {
      const map = call(original, self, []) as object
      call(weakSet, maps, [map, self])
      return map
    }),
  )
  for (const name of ['setNamedItem', 'setNamedItemNS']) {
    wrap(proto('NamedNodeMap'), name, 'value', (original) =>
      method(name, (self, args) => {
        const el = call(weakGet, maps, [self])
        // Every map comes from the getter above; one that did not is not
        // known to be harmless.
        if (el === undefined) throw new TypeErr('a plugin window sets attributes through their element')
        return attrRefused(el, args[0]) ? null : call(original, self, copy(args))
      }),
    )
  }
  /** A write to an `Attr` itself. The value is read before its owner is asked
   *  for: reading it can run the page's code, which could give the `Attr` to a
   *  `<link>` meanwhile. */
  const attrWrite = (name: string, owner: object | undefined, nullable: boolean): void => {
    wrap(owner, name, 'set', (original) =>
      method(name, (self, args) => {
        const value = nullable && (args[0] === null || args[0] === undefined) ? null : Str(args[0])
        const el = call(nodeType, self, []) === 2 ? call(attrOwner, self, []) : null
        if (el === null || !guarded(el) || call(attrNS, self, []) !== null) return call(original, self, [value])
        if (refused(el, call(attrName, self, []) as string, value ?? '')) return undefined
        return call(original, self, [value])
      }),
    )
  }
  attrWrite('value', proto('Attr'), false)
  attrWrite('nodeValue', Node_, true)
  attrWrite('textContent', Node_, true)
  const property = (owner: object | undefined, prop: string, attr: string): void => {
    wrap(owner, prop, 'set', (original) =>
      method(prop, (self, args) => {
        const value = Str(args[0])
        if (refused(self, attr, value)) return undefined
        return call(original, self, [value])
      }),
    )
  }
  const Link_ = proto('HTMLLinkElement')
  property(Link_, 'rel', 'rel')
  property(Link_, 'relList', 'rel')
  property(proto('HTMLMetaElement'), 'httpEquiv', 'http-equiv')
  for (const name of ['HTMLIFrameElement', 'HTMLFrameElement', 'HTMLFrameSetElement', 'HTMLObjectElement', 'HTMLEmbedElement', 'HTMLFencedFrameElement', 'HTMLPortalElement']) {
    const owner = proto(name)
    if (owner === undefined) continue
    for (const key of ownKeys(owner)) {
      if (typeof key !== 'string' || gopd(owner, key)?.set === undefined) continue
      // Read by no one: a value is not even turned into a string.
      wrap(owner, key, 'set', () => method(key, (self) => void refused(self, key, '')))
    }
  }
  wrap(
    Link_,
    'relList',
    'get',
    (original) =>
      method('relList', (self) => {
        const list = call(original, self, []) as object
        call(weakSet, relLists, [list, self])
        return list
      }),
    true,
  )
  const Tokens_ = proto('DOMTokenList')
  /** A token added to a link's `relList`: only `stylesheet` may be. */
  const tokenRefused = (list: unknown, token: string): boolean => {
    const el = call(weakGet, relLists, [list])
    return el !== undefined && refused(el, 'rel', token)
  }
  wrap(Tokens_, 'add', 'value', (original) =>
    method('add', (self, args) => {
      if (call(weakHas, relLists, [self]) !== true) return call(original, self, copy(args))
      const out = copy(args)
      for (let i = 0; i < out.length; i++) {
        out[i] = Str(out[i])
        if (tokenRefused(self, out[i] as string)) return undefined
      }
      return call(original, self, out)
    }),
  )
  wrap(Tokens_, 'toggle', 'value', (original) =>
    method('toggle', (self, args) => {
      if (args.length < 1 || call(weakHas, relLists, [self]) !== true) return call(original, self, copy(args))
      const token = Str(args[0])
      // `toggle(token, false)` only takes away.
      if ((args.length < 2 || args[1]) && tokenRefused(self, token)) return false
      return call(original, self, withArg(args, 0, token))
    }),
  )
  wrap(Tokens_, 'replace', 'value', (original) =>
    method('replace', (self, args) => {
      if (args.length < 2 || call(weakHas, relLists, [self]) !== true) return call(original, self, copy(args))
      const from = Str(args[0])
      const to = Str(args[1])
      if (tokenRefused(self, to)) return false
      return call(original, self, [from, to])
    }),
  )
  wrap(Tokens_, 'value', 'set', (original) =>
    method('value', (self, args) => {
      const value = Str(args[0])
      if (tokenRefused(self, value)) return undefined
      return call(original, self, [value])
    }),
  )

  // --- markup that names one is parsed aside and cleaned
  /** An element like `context` in a document made for this one parse, as
   *  markup is read by an XML parser only in an XML document. */
  const aside = (context: unknown, xml: boolean): Element => {
    const doc = xml ? call(xmlDocument, implementation, [null, 'r', null]) : newHtml()
    const prefix = call(prefixOf, context, []) as string | null
    const name = call(localName, context, []) as string
    return call(createElementNSOf, doc, [call(namespaceURI, context, []), prefix === null ? name : prefix + ':' + name]) as Element
  }
  /** Where the children of an element, or of a shadow root, are. */
  const childrenOf = (el: unknown): unknown => (call(nodeType, el, []) === 1 && htmlName(el) === 'template' ? call(templateContent, el, []) : el)
  /** `html` parsed as `context`'s children, cleaned, as a fragment. */
  const fragment = (context: unknown, xml: boolean, html: string): DocumentFragment => {
    const into = aside(context, xml)
    letThrough(innerHTMLSet, into, [html], html)
    const from = childrenOf(into)
    scrub(from)
    const out = call(createFragmentOf, documentOf(into), []) as DocumentFragment
    for (let child = call(firstChild, from, []); child !== null; child = call(firstChild, from, [])) call(appendChild, out, [child])
    return out
  }
  /** In one step, so the page's code runs only once all of it is in. */
  const replaceContents = (self: unknown, made: DocumentFragment): void => {
    const to = childrenOf(self)
    call(call(nodeType, to, []) === 1 ? fillElement : fillFragment, to, [made])
  }
  /** What markup is read as the contents of: `node` itself, or `body` for
   *  what is no element. */
  const contextOf = (node: unknown): unknown => (call(nodeType, node, []) === 1 ? node : call(createElementOf, newHtml(), ['body']))
  const text = (value: unknown): string => (value === null ? '' : Str(value))
  const Shadow_ = proto('ShadowRoot')
  const shadowHost = taken(Shadow_, 'host', 'get')

  for (const owner of [Element_, Shadow_]) {
    const context = (self: unknown): unknown => (owner === Shadow_ ? call(shadowHost, self, []) : self)
    wrap(
      owner,
      'innerHTML',
      'set',
      (original) =>
        method('innerHTML', (self, args) => {
          const html = text(args[0])
          const xml = isXml(documentOf(self))
          if (!xml && !suspect(html)) return call(original, self, [html])
          return replaceContents(self, fragment(context(self), xml, html))
        }),
      owner === Element_,
    )
    wrap(owner, 'setHTMLUnsafe', 'value', (original) =>
      method('setHTMLUnsafe', (self, args) => {
        if (args.length === 0) return call(original, self, [])
        const html = Str(args[0])
        if (args.length > 1 && args[1] !== undefined && args[1] !== null) throw new TypeErr('setHTMLUnsafe takes no options in a plugin window')
        if (!suspect(html)) return call(original, self, [html])
        return replaceContents(self, fragment(context(self), false, html))
      }),
    )
  }
  wrap(
    Element_,
    'outerHTML',
    'set',
    (original) =>
      method('outerHTML', (self, args) => {
        const html = text(args[0])
        const xml = isXml(documentOf(self))
        if (!xml && !suspect(html)) return call(original, self, [html])
        const parent = call(parentNode, self, [])
        // No parent, or the document: the original's own answer.
        if (parent === null || call(nodeType, parent, []) === 9) return call(original, self, [''])
        const made = fragment(contextOf(parent), xml, html)
        call(insertBefore, parent, [made, self])
        // The page's code may have run, and moved it.
        detach(self)
        return undefined
      }),
    true,
  )
  /** For `insertAdjacentHTML` and a range, the contents of `html` are read
   *  as the contents of `body`. */
  const bodyFor = (context: unknown, xml: boolean): unknown => (!xml && htmlName(context) === 'html' ? call(createElementOf, newHtml(), ['body']) : context)
  wrap(
    Element_,
    'insertAdjacentHTML',
    'value',
    (original) =>
      method('insertAdjacentHTML', (self, args) => {
        if (args.length < 2) return call(original, self, copy(args))
        const where = Str(args[0])
        const html = Str(args[1])
        const xml = isXml(documentOf(self))
        if (!xml && !suspect(html)) return call(original, self, [where, html])
        const at = low(where)
        const outside = at === 'beforebegin' || at === 'afterend'
        if (!outside && at !== 'afterbegin' && at !== 'beforeend') return call(original, self, [where, ''])
        const parent = outside ? call(parentNode, self, []) : self
        if (parent === null || call(nodeType, parent, []) === 9) return call(original, self, [where, ''])
        const made = fragment(bodyFor(contextOf(parent), xml), xml, html)
        if (at === 'beforeend') call(appendChild, self, [made])
        else call(insertBefore, parent, [made, at === 'beforebegin' ? self : at === 'afterbegin' ? call(firstChild, self, []) : call(nextSibling, self, [])])
        return undefined
      }),
    true,
  )
  wrap(
    proto('Range'),
    'createContextualFragment',
    'value',
    (original) =>
      method('createContextualFragment', (self, args) => {
        if (args.length === 0) return call(original, self, [])
        const html = Str(args[0])
        const start = call(rangeStart, self, [])
        const doc = documentOf(start)
        const xml = isXml(doc)
        if (!xml && !suspect(html)) return call(original, self, [html])
        const type = call(nodeType, start, []) as number
        const at = type === 1 || type === 9 || type === 11 ? start : call(parentNode, start, [])
        const into = aside(bodyFor(at === null ? contextOf(doc) : contextOf(at), xml), xml)
        // Through a range, so its scripts run once inserted, as they would.
        const range = call(createRangeOf, documentOf(into), [])
        call(selectContents, range, [into])
        const made = letThrough(original, range, [html], html)
        scrub(made)
        return call(adoptNode, doc, [made])
      }),
    true,
  )
  // A document of its own: cleaned as it is, whatever the parser was.
  wrap(
    proto('DOMParser'),
    'parseFromString',
    'value',
    (original) =>
      method('parseFromString', (self, args) => {
        if (args.length < 2) return call(original, self, copy(args))
        const html = Str(args[0])
        const type = Str(args[1])
        const made = letThrough(original, self, [html, type], html)
        scrub(made)
        return made
      }),
    true,
  )

  // --- the document's own writers
  for (const owner of [Document_, proto('HTMLDocument')]) {
    // After the page has loaded a write replaces the document, listeners and
    // all, so a window never had a use for one.
    for (const name of ['write', 'writeln', 'open']) {
      wrap(owner, name, 'value', () =>
        method(name, (self) => {
          say(self as object, 'write')
          return name === 'open' ? self : undefined
        }),
      )
    }
    wrap(owner, 'execCommand', 'value', (original) =>
      method('execCommand', (self, args) => {
        if (args.length === 0) return call(original, self, [])
        const command = Str(args[0])
        if (low(command) !== 'inserthtml') return call(original, self, withArg(args, 0, command))
        const value = text(args[2])
        const clean = strict(value)
        // Nothing left of it: nothing to insert.
        return clean === '' && value !== '' ? false : call(original, self, [command, args[1], clean])
      }),
    )
  }
  // A paste's markup is parsed by the engine itself, past the policy: where it
  // names one, Hew cleans it and puts it in instead.
  const inputType = taken(proto('InputEvent'), 'inputType', 'get')
  const dataTransfer = taken(proto('InputEvent'), 'dataTransfer', 'get')
  const getData = taken(proto('DataTransfer'), 'getData')
  const preventDefault = taken(proto('Event'), 'preventDefault')
  const execCommand = taken(Document_, 'execCommand') ?? taken(proto('HTMLDocument'), 'execCommand')
  if (inputType !== undefined && dataTransfer !== undefined) {
    w.addEventListener(
      'beforeinput',
      (ev) => {
        // Only the person's: a page's own event brings nothing in.
        if (!ev.isTrusted || call(indexOf, call(inputType, ev, []), ['insert']) !== 0) return
        const data = call(dataTransfer, ev, []) as object | null
        if (data === null) return
        const html = call(getData, data, ['text/html']) as string
        if (!suspect(html) && !has(DECLARES, html)) return
        call(preventDefault, ev, [])
        let went = false
        const clean = call(trim, strict(html, true, () => void (went = true)), []) as string
        if (!went && clean !== '' && call(execCommand, D, ['insertHTML', false, clean]) === true) return
        say(ev, 'paste')
        call(execCommand, D, ['insertText', false, call(getData, data, ['text/plain'])])
      },
      { capture: true },
    )
  }

  // --- what makes nodes of a string past the policy is removed
  /** The prototypes of every kind of node, with the names of their classes. */
  const nodeKinds: { cls: object; owner: object }[] = []
  for (const name of O.getOwnPropertyNames(w)) {
    if (!/^[A-Z]/.test(name)) continue
    let cls: unknown
    try {
      cls = (w as unknown as Record<string, unknown>)[name]
    } catch {
      /* a global that cannot be read is no kind of node */
    }
    if (typeof cls !== 'function') continue
    const owner = (cls as { prototype?: object }).prototype
    for (let up: object | null = owner ?? null; up !== null; up = O.getPrototypeOf(up) as object | null) {
      if (up !== Node_) continue
      nodeKinds.push({ cls, owner: owner as object })
      break
    }
  }
  const remove = (owner: object, name: string): void => {
    try {
      delete (owner as Record<string, unknown>)[name]
    } catch {
      /* judged below */
    }
    if (gopd(owner, name) !== undefined) failed.push(name)
  }
  /** By family, wherever a member of it is: a name that has HTML in it and is
   *  not one of these. The plain `...HTMLUnsafe` calls give their string to
   *  the policy. */
  const kept = (name: string): boolean => /^(?:innerHTML|outerHTML|insertAdjacentHTML|getHTML)$/.test(name) || (/HTMLUnsafe$/.test(name) && !/^stream/.test(name))
  for (const { cls, owner } of nodeKinds) {
    for (const name of O.getOwnPropertyNames(cls)) if (/html/i.test(name)) remove(cls, name)
    for (const name of O.getOwnPropertyNames(owner)) {
      if (!/html/i.test(name)) continue
      if (!kept(name)) remove(owner, name)
      else if (/HTMLUnsafe$/.test(name) && name !== 'setHTMLUnsafe') {
        wrap(owner, name, 'value', (original) =>
          method(name, (self, args) => {
            if (args.length === 0) return call(original, self, [])
            const html = Str(args[0])
            if (args.length > 1 && args[1] !== undefined && args[1] !== null) throw new TypeErr(`${name} takes no options in a plugin window`)
            return call(original, self, [strict(html)])
          }),
        )
      }
    }
  }
  try {
    define(w, 'XSLTProcessor', { value: undefined, writable: false, enumerable: false, configurable: false })
  } catch {
    failed.push('XSLTProcessor')
  }

  // --- nothing forbidden is put anywhere
  /** An argument as the engine will read it: a node as it is, any other
   *  object as its text, read now, so none of the page's code runs between
   *  the check and the insertion. */
  const incoming = (value: unknown): unknown => {
    if (value === null || value === undefined || typeof value === 'string' || typeof value === 'number' || typeof value === 'boolean' || typeof value === 'symbol') return value
    try {
      call(nodeType, value, [])
      return value
    } catch {
      // Not a node, or no stack to ask with: text either way, never a node
      // that was not looked through.
      return Str(value)
    }
  }
  /** Puts a check in front of a call that inserts the nodes among its
   *  arguments, from the `first`th to the `last`th. A refused call does
   *  nothing, and says so on the console. */
  const place = (owner: object | undefined, name: string, part: 'value' | 'set', first: number, last: number, answer: (sent: unknown[]) => unknown): void => {
    wrap(owner, name, part, (original) =>
      method(name, (self, args) => {
        const sent = copy(args)
        for (let i = 0; i < sent.length; i++) sent[i] = incoming(sent[i])
        for (let i = first; i <= last && i < sent.length; i++) {
          const value = sent[i]
          // An `object` or `embed` element can say it is a function.
          if (value === null || (typeof value !== 'object' && typeof value !== 'function')) continue
          const found = dirty(value)
          if (found === '') continue
          say(value, found)
          return answer(sent)
        }
        return call(original, self, sent)
      }),
    )
  }
  const nothing = (): undefined => undefined
  const same = (sent: unknown[]): unknown => sent[0]
  const ALL = 0xffffffff
  for (const { owner } of nodeKinds) {
    for (const name of ['append', 'prepend', 'replaceChildren', 'before', 'after', 'replaceWith']) place(owner, name, 'value', 0, ALL, nothing)
    for (const name of ['appendChild', 'insertBefore']) place(owner, name, 'value', 0, 0, same)
    place(owner, 'replaceChild', 'value', 0, 0, (sent) => sent[1])
    place(owner, 'moveBefore', 'value', 0, 0, nothing)
    place(owner, 'insertAdjacentElement', 'value', 1, 1, () => null)
    for (const name of ['body', 'caption', 'tHead', 'tFoot']) place(owner, name, 'set', 0, 0, nothing)
  }
  for (const name of ['insertNode', 'surroundContents']) place(proto('Range'), name, 'value', 0, 0, nothing)
  for (const name of ['HTMLSelectElement', 'HTMLOptionsCollection']) place(proto(name), 'add', 'value', 0, 0, nothing)

  // A window where the wrapping did not take does not start.
  if (gopd(Element_, 'setAttribute')?.value === setAttribute) failed.push('setAttribute')
  if (gopd(Node_, 'appendChild')?.value === appendChild) failed.push('appendChild')
  try {
    watch(D)
  } catch {
    failed.push('MutationObserver')
  }

  const parsePage = (html: string): Document => letThrough(parseFromString, newParser(), [html, 'text/html'], html) as Document
  return { failed, parsePage, scrub, watch }
}
