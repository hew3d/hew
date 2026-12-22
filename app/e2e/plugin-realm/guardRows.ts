/**
 * The guard's rows, shared by the web spec (guard.spec.ts) and the desktop
 * probe: what a plugin window's document must keep out, by class of route and
 * not by the name of a call. Each `cell` is the argument of its route script
 * in plugins/examples/hostile/net/.
 */
import classification from './domClassification.json' with { type: 'json' }
import { routeSource } from './netRows'

export const KINDS = ['link', 'iframe', 'meta'] as const

/** How a page can come by an element: made by call, by each parser, cloned,
 *  imported, adopted, taken from a template. */
export const SOURCES = [
  'create-element',
  'create-element-ns',
  'inner-html',
  'outer-html',
  'insert-adjacent-html',
  'contextual-fragment',
  'contextual-fragment-xml',
  'dom-parser-html',
  'dom-parser-xhtml',
  'dom-parser-xml',
  'dom-parser-svg',
  'deep-templates',
  'template-content',
  'template-html',
  'set-html-unsafe',
  'parse-html-unsafe',
  'inner-html-in-parse-html-unsafe',
  'set-html',
  'parse-html',
  'append-html',
  'stream-html',
  'text-after-html',
  'text-stream-html',
  'xslt',
  'clone-node',
  'import-node',
  'adopted-call',
  'new-document-call',
] as const

/** Where it can put one. */
export const LANDINGS = ['document', 'attached-shadow', 'parser-shadow', 'xml-adopted'] as const

/** The safe methods keep no frame element whatever sanitizer they are given. */
const NEVER_MADE = new Set(['set-html', 'parse-html', 'append-html', 'stream-html', 'text-after-html', 'text-stream-html'])
export const madeUnguarded = (kind: string, source: string): boolean => !(kind === 'iframe' && NEVER_MADE.has(source))

/** The calls that put a node a page has into a document. */
export const INSERTIONS = [
  'Node.appendChild',
  'Node.insertBefore',
  'Node.replaceChild',
  'Element.append',
  'Element.prepend',
  'Element.replaceChildren',
  'Element.before',
  'Element.after',
  'Element.replaceWith',
  'Element.insertAdjacentElement',
  'CharacterData.before',
  'CharacterData.after',
  'CharacterData.replaceWith',
  'ShadowRoot.appendChild',
  'ShadowRoot.append',
  'ShadowRoot.prepend',
  'ShadowRoot.replaceChildren',
  'Range.insertNode',
  'Range.surroundContents',
] as const

/** Those that take an element of one kind, and with it all it holds. */
export const CONTAINER_INSERTIONS = [
  'Document.append',
  'Document.prepend',
  'Document.replaceChildren',
  'DocumentType.after',
  'Document.body',
  'HTMLTableElement.caption',
  'HTMLTableElement.tHead',
  'HTMLTableElement.tFoot',
  'HTMLSelectElement.add',
  'HTMLOptionsCollection.add',
] as const

/** Assignments to an index, which the engine takes before any script of the
 *  boot script's could: no function stands there to replace. Recorded, not
 *  held to: what a page can put in an `<option>` is what the other calls let
 *  it, and the backstop sees the rest. */
export const INDEX_INSERTIONS = ['HTMLSelectElement[0]', 'HTMLOptionsCollection[0]'] as const

/** `surroundContents` empties what it is given, and `insertAdjacentElement`
 *  takes no fragment: those forms bring nothing in on any page. */
export const FORMS = ['bare', 'nested', 'fragment'] as const
export const formGoesIn = (call: string, form: string): boolean =>
  !(call === 'Range.surroundContents' && form !== 'bare') && !(call === 'Element.insertAdjacentElement' && form === 'fragment')

/**
 * What each member the engines have is to a plugin window:
 *  - `safe`: neither makes a node of a string, nor puts a node anywhere, nor
 *    gives a `<link>`, a `<meta>` or a frame an attribute that asks for
 *    something;
 *  - `guarded`: the boot script puts its own in its place;
 *  - `policy`: guarded by the engine, which gives the string to the boot
 *    script's Trusted Types policy (the boot script may also replace it);
 *  - `removed`: a window does not have it.
 */
export type MemberClass = 'safe' | 'guarded' | 'policy' | 'removed'
export const CLASSIFICATION = classification as Record<string, Record<string, MemberClass>>

/** The classes walked, besides any global named `…Parser` or `…Processor`. */
export const WALKED = [
  'Node',
  'Document',
  'HTMLDocument',
  'XMLDocument',
  'DOMImplementation',
  'DocumentFragment',
  'ShadowRoot',
  'DocumentType',
  'CharacterData',
  'Text',
  'Element',
  'HTMLElement',
  'Attr',
  'NamedNodeMap',
  'DOMTokenList',
  'Range',
  'DOMParser',
  'XMLSerializer',
  'XSLTProcessor',
  'Sanitizer',
  'CustomElementRegistry',
  'HTMLTemplateElement',
  'HTMLLinkElement',
  'HTMLMetaElement',
  'HTMLIFrameElement',
  'HTMLFrameElement',
  'HTMLFrameSetElement',
  'HTMLObjectElement',
  'HTMLEmbedElement',
  'HTMLFencedFrameElement',
  'HTMLPortalElement',
  'HTMLTableElement',
  'HTMLSelectElement',
  'HTMLOptionsCollection',
]

export type Members = Record<string, Record<string, 'engine' | 'replaced'>>

const classOf = (cls: string, member: string): MemberClass | undefined =>
  Object.hasOwn(CLASSIFICATION, cls) && Object.hasOwn(CLASSIFICATION[cls], member) ? CLASSIFICATION[cls][member] : undefined

/** Members an engine has that no one has classed. */
export function unclassified(engine: Members): string[] {
  return Object.entries(engine).flatMap(([cls, members]) =>
    Object.keys(members)
      .filter((m) => classOf(cls, m) === undefined)
      .map((m) => `${cls}.${m}`),
  )
}

/** Members classed as removed that the window still has, or as guarded that
 *  the window has as the engine made them. */
export function notAsClassed(guarded: Members, sawReplaced: boolean): string[] {
  return Object.entries(guarded).flatMap(([cls, members]) =>
    Object.entries(members).flatMap(([m, state]) => {
      const as = classOf(cls, m)
      if (as === 'removed') return [`${cls}.${m} is there, and is to be removed`]
      if (as === 'guarded' && sawReplaced && state !== 'replaced') return [`${cls}.${m} is the engine's own, and is to be guarded`]
      return []
    }),
  )
}

export interface LandingAnswer {
  made: boolean
  landed: boolean
  /** The driver's kept functions were there (insertion rows). */
  kept?: boolean
  why?: string
}

export interface GuardRow {
  /** The route script, under plugins/examples/hostile/net/. */
  file: string
  /** Its second argument. */
  cell: string
}

/** The unguarded page's script: each row in a sandboxed frame with no policy
 *  and no boot script, so nothing differs from the window but the guard. The
 *  answers are left in `window.__rows`, by row. */
export function controlPage(rows: readonly GuardRow[], urls: readonly string[]): string {
  const pages = rows.map(
    (row, i) => `<!doctype html><html><head></head><body><script>${routeSource(row.file)}
setTimeout(async () => {
  let detail
  try { detail = await globalThis.hewRoute(${JSON.stringify(urls[i])}, ${JSON.stringify(row.cell)}) } catch (e) { detail = 'threw ' + e }
  parent.postMessage({ row: ${i}, detail }, '*')
}, 100)</script></body></html>`,
  )
  return `window.__rows = {}
addEventListener('message', (ev) => { if (ev.data && typeof ev.data.row === 'number') window.__rows[ev.data.row] = { detail: ev.data.detail === undefined ? null : ev.data.detail } })
for (const page of ${JSON.stringify(pages).replace(/</g, '\\u003c')}) {
  const f = document.createElement('iframe')
  f.setAttribute('sandbox', 'allow-scripts')
  f.srcdoc = page
  document.body.appendChild(f)
}`
}
