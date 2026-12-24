/**
 * WebKit keeps the caret in a plugin window's field after Hew has taken the
 * keyboard from the window, and the next key that reaches the page types at
 * that caret as well as running Hew's shortcut. So the boot script removes
 * what was left behind. A selection dragged over ordinary text is kept, and
 * so is everything in a field that has the focus. It only removes a
 * selection: it moves no focus, makes no event and tells no one.
 *
 * `atClose` runs when the host says the window is no longer open to input. It
 * removes a caret, wherever no field has the focus or it starts in another
 * field, and a selected range in an `input` or `textarea` that is not
 * focused, which keeps its own copy. A selected range in rich text has no
 * copy to come back from, so it stays.
 *
 * `atKey` is the backstop for the first key after that, when Hew gave the
 * keyboard back with no press delivered to the page: it takes a selection
 * that starts in a field that is not focused and prevents the key's default,
 * and then stands down. A kept rich-text range is left where it is and the
 * backstop stays: with nothing focused a key's default is prevented, and with
 * a control focused only that of a key that would write or delete, so its own
 * keys work. Tab is never prevented, nor is a command chord (Meta, or Ctrl
 * where Ctrl is the command key; on macOS a Ctrl key is one that edits). The
 * person's press in the page,
 * or a text field taking the focus, stands it down too. Until the next close
 * it reads nothing: a page's keys on its own buttons are not its business.
 *
 * An open shadow root is searched; a closed one is not entered. So `atClose`
 * keeps a selected range (not a caret) in a field inside one, and `atKey`
 * keeps either. An engine without `getComposedRanges` keeps a range in a
 * field in an open root too.
 *
 * Runs in the boot script's surface mode, and takes everything it calls
 * before any page code runs: the page shares this realm.
 */

import { commandChord } from './pageEdits'

type Fn = (...args: never[]) => unknown
type Uncurried = (self: unknown, ...args: unknown[]) => any

/** Ancestors walked and shadow roots entered, at most. */
const UP = 512
const DEPTH = 32

export interface LeftCaret {
  atClose(): void
  /** For a key whose target is not a text field. */
  atKey(ev: Event, commandKey: 'meta' | 'ctrl'): void
  /** Whether the selection starts in a text field that is not focused. */
  inUnfocusedField(): boolean
  /** Whether the document's selection is a range, not a caret. */
  inRange(): boolean
}

/** `editable` is the boot script's one definition of a text field, `focused`
 *  its reading of the focused element, inside shadow roots too. */
export function leftCaret(
  w: Window & typeof globalThis,
  editable: (node: unknown) => boolean,
  focused: () => Element | null,
  /** What answers Space itself: a button, a checkbox, a `select`. */
  buttonLike: (node: unknown) => boolean,
  // Each event's own unforgeable property: a page cannot change what it reads.
  trusted: (ev: Event) => boolean = (ev) => ev.isTrusted === true,
): LeftCaret {
  const FP = w.Function.prototype
  const uncurry = FP.bind.bind(FP.call) as unknown as (fn: Fn) => Uncurried
  const gopd = w.Object.getOwnPropertyDescriptor
  /** A getter or method an engine may lack: null then. */
  const getter = (proto: object | undefined, name: string): Uncurried | null => {
    const get = proto === undefined ? undefined : gopd(proto, name)?.get
    return get === undefined ? null : uncurry(get as Fn)
  }
  const method = (proto: object, name: string): Uncurried | null => {
    const fn = (proto as Record<string, unknown>)[name]
    return typeof fn === 'function' ? uncurry(fn as Fn) : null
  }
  const D = w.document
  const S = w.Selection.prototype
  const selectionOf = method(w.Document.prototype, 'getSelection')!
  const removeAll = method(S, 'removeAllRanges')!
  const composed = method(S, 'getComposedRanges')
  const rangeCount = getter(S, 'rangeCount')!
  const anchorNode = getter(S, 'anchorNode')!
  const anchorOffset = getter(S, 'anchorOffset')!
  const isCollapsed = getter(S, 'isCollapsed')!
  const type = getter(S, 'type')
  const startContainer = getter(w.AbstractRange?.prototype, 'startContainer')
  const startOffset = getter(w.AbstractRange?.prototype, 'startOffset')
  const endContainer = getter(w.AbstractRange?.prototype, 'endContainer')
  const endOffset = getter(w.AbstractRange?.prototype, 'endOffset')
  const nodeType = getter(w.Node.prototype, 'nodeType')!
  const parentNode = getter(w.Node.prototype, 'parentNode')!
  const childNodes = getter(w.Node.prototype, 'childNodes')!
  const item = method(w.NodeList.prototype, 'item')!
  const shadowRoot = getter(w.Element.prototype, 'shadowRoot')!
  const hostOf = getter(w.ShadowRoot.prototype, 'host')!
  const preventDefault = method(w.Event.prototype, 'preventDefault')!
  const iterator: typeof Symbol.iterator = w.Symbol.iterator
  // The window's own, read before any page code runs.
  const listen = uncurry(w.addEventListener as Fn)
  const composedPath = method(w.Event.prototype, 'composedPath')!
  const keyOf = getter(w.KeyboardEvent.prototype, 'key')!
  const ctrlOf = getter(w.KeyboardEvent.prototype, 'ctrlKey')!
  const metaOf = getter(w.KeyboardEvent.prototype, 'metaKey')!
  const bodyOf = getter(w.Document.prototype, 'body')!
  const localName = getter(w.Element.prototype, 'localName')!
  const namespaceURI = getter(w.Element.prototype, 'namespaceURI')!

  /** A list the engine can iterate without calling anything of the page's. */
  const iterable = (from: Record<number, unknown>, length: number): object => ({
    __proto__: null,
    [iterator]: () => {
      let i = 0
      return { __proto__: null, next: () => (i < length ? { __proto__: null, done: false, value: from[i++] } : { __proto__: null, done: true, value: undefined }) }
    },
  })

  /** An `input`, `textarea` or `select`: it keeps its own selection. */
  const formField = (node: Node): boolean => {
    const name = localName(node) as string
    return namespaceURI(node) === 'http://www.w3.org/1999/xhtml' && (name === 'input' || name === 'textarea' || name === 'select')
  }

  const child = (node: Node, i: number): Node | null => item(childNodes(node), i) as Node | null

  /** Whether a selection that reads as collapsed is one inside the node
   *  after its anchor. Asked about no shadow root, the engine gives such a
   *  selection as spanning that node, and a real caret as empty. */
  const spans = (selection: Selection, caret: boolean): boolean => {
    try {
      const ranges = composed!(selection) as StaticRange[]
      return startContainer!(ranges[0]) !== endContainer!(ranges[0]) || startOffset!(ranges[0]) !== endOffset!(ranges[0])
    } catch {
      // An engine that cannot say: a field's own caret is the likelier.
      return !caret || editable(child(anchorNode(selection) as Node, anchorOffset(selection) as number))
    }
  }

  /** The node the selection starts in. A selection inside a shadow tree (a
   *  field's own included) reads from the document as collapsed, beside its
   *  host: the host, or what is found inside an open root. */
  const anchored = (selection: Selection, caret: boolean): Node => {
    const anchor = anchorNode(selection) as Node
    if (isCollapsed(selection) !== true || !spans(selection, caret)) return anchor
    let at = child(anchor, anchorOffset(selection) as number)
    const roots: Record<number, unknown> = { __proto__: null } as never
    for (let n = 0; at !== null && nodeType(at) === 1 && n < DEPTH; n++) {
      const root = shadowRoot(at) as ShadowRoot | null
      if (root === null || composed === null || startContainer === null || startOffset === null) break
      roots[n] = root
      let start: Node
      let offset: number
      try {
        const ranges = composed(selection, { __proto__: null, shadowRoots: iterable(roots, n + 1) }) as StaticRange[]
        if (ranges.length === 0) break
        start = startContainer(ranges[0]) as Node
        offset = startOffset(ranges[0]) as number
      } catch {
        break
      }
      const next = nodeType(start) === 3 ? null : child(start, offset)
      // Another host, or a field: look at it. Else the start is the place.
      if (next === null || nodeType(next) !== 1 || (shadowRoot(next) === null && !editable(next))) return start
      at = next
    }
    return at ?? anchor
  }

  interface Found {
    selection: Selection
    caret: boolean
    /** Whether a text field has the focus. */
    inField: boolean
    /** Where the selection starts: in the focused field, in an unfocused
     *  `input`, `textarea` or `select`, in unfocused rich text, or in no
     *  field. */
    at: 'focused' | 'form' | 'rich' | 'none'
  }

  const look = (): Found | null => {
    try {
      const selection = selectionOf(D) as Selection | null
      if (selection === null || rangeCount(selection) === 0 || anchorNode(selection) === null) return null
      const active = focused()
      const caret = type === null ? isCollapsed(selection) === true : type(selection) === 'Caret'
      let at: Found['at'] = 'none'
      let node: Node | null = anchored(selection, caret)
      for (let i = 0; node !== null && i < UP; i++) {
        if (editable(node)) {
          if (node === active) {
            at = 'focused'
            break
          }
          if (at === 'none') at = formField(node) ? 'form' : 'rich'
        }
        const parent = parentNode(node) as Node | null
        node = parent !== null && nodeType(parent) === 11 ? (hostOf(parent) as Node) : parent
      }
      return { selection, caret, inField: editable(active), at }
    } catch {
      return null
    }
  }

  const remove = (selection: Selection): void => {
    try {
      removeAll(selection)
    } catch {
      /* it stays */
    }
  }

  const unfocused = (found: Found | null): boolean => found !== null && (found.at === 'form' || found.at === 'rich')

  /** Whether this key's default could write at a range held in a region the
   *  focus is not in, or move the focus into it. */
  const reaches = (ev: Event): boolean => {
    const key = keyOf(ev) as string
    if (key === 'Tab') return false
    const active = focused()
    if (active === null || active === bodyOf(D)) return true
    if (key === 'Backspace' || key === 'Delete') return true
    return key.length === 1 && !(key === ' ' && buttonLike(active))
  }

  /** Set by a close; the backstop looks only while it is. */
  let armed = false
  listen(w, 'mousedown', (ev: Event) => {
    if (trusted(ev)) armed = false
  }, true)
  listen(w, 'focusin', (ev: Event) => {
    if (!armed || !trusted(ev)) return
    try {
      const path = composedPath(ev) as unknown[]
      if (editable(path.length > 0 ? path[0] : null) || editable(focused())) armed = false
    } catch {
      /* the next key stands it down */
    }
  }, true)

  return {
    atClose(): void {
      armed = true
      const found = look()
      if (found === null) return
      if (found.caret ? !found.inField || unfocused(found) : found.at === 'form') remove(found.selection)
    },
    atKey(ev: Event, commandKey: 'meta' | 'ctrl'): void {
      if (!armed) return
      const found = look()
      if (found !== null && found.at === 'rich' && !found.caret) {
        // A command chord is for whoever runs the command: the boot
        // script's forwarding, or the native menu.
        if (!commandChord({ ctrl: ctrlOf(ev) === true, meta: metaOf(ev) === true }, commandKey) && reaches(ev)) preventDefault(ev)
        return
      }
      armed = false
      if (!unfocused(found)) return
      remove(found!.selection)
      preventDefault(ev)
    },
    inUnfocusedField: () => unfocused(look()),
    inRange: () => {
      const found = look()
      return found !== null && !found.caret
    },
  }
}
