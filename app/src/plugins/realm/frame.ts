/* oxlint-disable lingui/no-unlocalized-strings -- protocol words, policy text and error names; nothing here is shown to a person. */
/**
 * A plugin realm's frame: a sandboxed `srcdoc` iframe (`allow-scripts` only,
 * so its origin is opaque) whose one inline script is the hash-pinned boot
 * script, and the handshake that gives it a control port.
 *
 * The page trusts nothing the frame says until it has checked, on the
 * window `message` event, that the message came from this frame's own
 * window (`event.source`) and carries the nonce written into this frame's
 * `srcdoc`. After that the frame and its Worker are reached only over the
 * two `MessagePort`s made here: the control port to the boot script, and
 * the realm port the boot script hands to the Worker.
 */

import bootSource from '../boot/boot-1.js?raw'
import bootHashFile from '../boot/boot-1.hash?raw'
import type { FocusEntry } from '../hostCore'

/** The base64 SHA-256 of the boot script, as both policies pin it. */
export const BOOT_HASH = bootHashFile.trim()

/** The boot script, exactly as it goes between the `<script>` tags. */
export const BOOT_SOURCE: string = bootSource

/**
 * The frame's own policy, applied by a `<meta>` before the boot script.
 * The page's policy applies too (a `srcdoc` frame inherits it), so a script
 * runs only when both allow it: the boot script by its hash, and the
 * `blob:` scripts the boot script makes (a background's Worker, a window's
 * package scripts), which the preview page policy allows too.
 */
export const REALM_CSP =
  `default-src 'none'; script-src blob: 'sha256-${BOOT_HASH}' 'wasm-unsafe-eval'; ` +
  `worker-src blob:; style-src blob: 'unsafe-inline'; img-src blob: data:; font-src blob: data:; ` +
  `media-src blob:; connect-src 'none'; frame-src 'none'; object-src 'none'; base-uri 'none'; form-action 'none'; ` +
  `webrtc 'block'`

/**
 * A plugin window's policy: the realm's, except that its page starts no
 * Worker of any kind (CB-RULINGS R47). A Worker a page starts would get
 * none of the background's lockdown, so dedicated, shared and service
 * workers are all refused; heavy work belongs in the background. And every
 * string that becomes markup goes to the one Trusted Types policy the boot
 * script makes (`sdk/plugin/src/domGuard.ts`); no page can make another.
 */
export const SURFACE_CSP = `${REALM_CSP.replace('worker-src blob:;', "worker-src 'none';")}; require-trusted-types-for 'script'; trusted-types default`

/** Each realm kind's frame policy. */
export const REALM_POLICY: Readonly<Record<RealmKind, string>> = { background: REALM_CSP, surface: SURFACE_CSP }

/** 16 random bytes, hex: the boot script accepts nothing else. */
export function makeNonce(): string {
  return Array.from(crypto.getRandomValues(new Uint8Array(16)), (b) => b.toString(16).padStart(2, '0')).join('')
}

/** Which realm a frame holds: a plugin's background (its Worker), or one of
 *  its windows (a page that runs in the frame itself). */
export type RealmKind = 'background' | 'surface'

/** The frame's whole document. `nonce` is hex and `kind` one of two words,
 *  so nothing in it needs escaping. */
export function realmSrcdoc(nonce: string, kind: RealmKind = 'background'): string {
  if (!/^[0-9a-f]{32}$/.test(nonce)) throw new Error('realm nonce must be 32 hex digits')
  if (kind !== 'background' && kind !== 'surface') throw new Error('realm kind must be background or surface')
  return (
    '<!doctype html><html><head>' +
    `<meta http-equiv="Content-Security-Policy" content="${REALM_POLICY[kind]}">` +
    `<meta name="hew-nonce" content="${nonce}">` +
    `<meta name="hew-realm" content="${kind}">` +
    `<script>${BOOT_SOURCE}</script>` +
    '</head><body></body></html>'
  )
}

export interface RealmFrame {
  frame: HTMLIFrameElement
  /** To and from the boot script. */
  control: MessagePort
  /** Frame `load` events after the first: anything above zero means the
   *  frame navigated, which a realm never does. */
  readonly extraLoads: number
  /** Removes the frame (which ends its Worker) and closes the control port. */
  remove(): void
}

export interface FrameOptions {
  /** How long the frame has to say it is ready. */
  handshakeMs: number
  /** Called once if the frame loads a second document. */
  onNavigate(): void
}

/**
 * Creates the frame under `mount` and completes the handshake: resolves
 * with the control port once the boot script has taken it, rejects with
 * `handshake_timeout` (and removes the frame) when it never says ready.
 */
export function createRealmFrame(mount: HTMLElement, opts: FrameOptions): Promise<RealmFrame> {
  const nonce = makeNonce()
  const frame = document.createElement('iframe')
  frame.setAttribute('sandbox', 'allow-scripts')
  frame.setAttribute('aria-hidden', 'true')
  frame.setAttribute('tabindex', '-1')
  frame.setAttribute('referrerpolicy', 'no-referrer')
  frame.style.cssText = 'position:absolute;width:0;height:0;border:0;visibility:hidden'
  let loads = 0
  let removed = false
  frame.addEventListener('load', () => {
    loads++
    if (loads > 1) opts.onNavigate()
  })
  frame.srcdoc = realmSrcdoc(nonce)
  mount.appendChild(frame)
  const remove = (): void => {
    if (removed) return
    removed = true
    frame.remove()
  }
  return handshake(frame, nonce, opts.handshakeMs, remove).then((control) => ({
    frame,
    control,
    get extraLoads() {
      return Math.max(0, loads - 1)
    },
    remove() {
      control.onmessage = null
      control.close()
      remove()
    },
  }))
}

/**
 * Waits for the boot script in `frame` to say it is ready with `nonce`, and
 * hands it one end of a new channel: resolves with the other. Rejects with
 * `handshake_timeout` (and calls `remove`) when it never says so. Only this
 * frame's own window, in its opaque origin, with its nonce, is heard, and
 * only once: a document the frame loads later reaches nothing.
 */
function handshake(frame: HTMLIFrameElement, nonce: string, handshakeMs: number, remove: () => void): Promise<MessagePort> {
  return new Promise<MessagePort>((resolve, reject) => {
    const timer = setTimeout(() => {
      globalThis.window?.removeEventListener('message', onReady)
      remove()
      reject(new Error('handshake_timeout'))
    }, handshakeMs)

    function onReady(ev: MessageEvent): void {
      const win = frame.contentWindow
      if (win === null || ev.source !== win) return
      if (ev.origin !== 'null') return
      const d = ev.data as { hew?: unknown; nonce?: unknown } | null
      if (d === null || typeof d !== 'object' || d.hew !== 'ready' || d.nonce !== nonce) return
      window.removeEventListener('message', onReady)
      clearTimeout(timer)
      const channel = new MessageChannel()
      win.postMessage({ hew: 'port', nonce }, '*', [channel.port2])
      resolve(channel.port1)
    }
    window.addEventListener('message', onReady)
  })
}

/**
 * Sends the Edit menu's copy and cut over the frame's window in place of
 * `port`. WebKit allows them only under a user gesture, which the menu's
 * event has, `window.postMessage` carries into the frame and a `MessagePort`
 * message does not. The send is synchronous: a later task has lost it. The
 * boot script takes these from its parent only.
 */
function carryGesture(frame: HTMLIFrameElement, port: MessagePort): void {
  const overPort = port.postMessage.bind(port) as (message: unknown, transfer?: Transferable[]) => void
  port.postMessage = (message: unknown, transfer?: Transferable[] | StructuredSerializeOptions): void => {
    const m = message as { t?: unknown; command?: unknown } | null
    if (m?.t === 'edit' && (m.command === 'copy' || m.command === 'cut')) {
      // The frame's origin is opaque, so no narrower target can be named.
      frame.contentWindow?.postMessage({ t: 'edit', command: m.command }, '*')
      return
    }
    overPort(message, transfer as Transferable[] | undefined)
  }
}

export interface SurfaceFrame {
  frame: HTMLIFrameElement
  /** To and from the boot script: the frame's one port to the host. */
  port: MessagePort
  /** Whether the frame is the page's focused element; false once removed. */
  focused(): boolean
  /** Takes the focus from the frame, back to the page. */
  blur(): void
  /** Calls `fn` each time the focus enters the frame from the page, with
   *  what moved it there (R40, `FocusEntry`). One listener; a second call
   *  replaces the first. */
  onFocusEnter(fn: (why: FocusEntry) => void): void
  /** Puts the focus back on the page's element that had it before it
   *  entered the frame, or on the page itself when that is gone. */
  restoreFocus(): void
  /** Removes the frame and closes the port. Safe to call twice. With
   *  `refocus` (R50: the plugin was stopped for taking the keyboard), a
   *  frame that has the focus gives it back to what had it before; an
   *  ordinary removal leaves the focus to the browser. */
  remove(refocus?: boolean): void
}

/** Whether an event is the person's own. Only tests replace it: jsdom
 *  cannot make a trusted event. */
export const eventTrust = { trusted: (ev: Event): boolean => ev.isTrusted }

/** The longest a Tab's move into a frame can take to show in the page. */
const TAB_MS = 500
/** The longest Hew's own `focus()` of a frame can take to show. */
const HOST_MOVE_MS = 100
/** How long after the focus leaves one of Hew's elements for no element the
 *  gate waits before it takes that as the person's own move. The browser
 *  reports a page taking the focus as the element's focusout first and the
 *  window's blur after, so the field still holds the keyboard between. */
const SETTLE_MS = 100

/**
 * The page's Tab presses and the element each focus left, for every surface
 * frame: listened for once. A Tab explains only the move it makes itself,
 * which the browser does at once, as the keydown's default: so it stops
 * counting when Hew prevents it, when the focus moves to another of Hew's
 * elements (where that Tab went), when the page loses the focus to anything
 * but a frame, when the key comes back up in the page (a Tab that went into
 * a frame comes up there), and after `TAB_MS`.
 */
const focusTrail = (() => {
  let tab: { ev: KeyboardEvent; at: number } | null = null
  let left: Element | null = null
  let leftAt = -Infinity
  let installed = false
  return {
    install(): void {
      if (installed) return
      installed = true
      // WebKit moves the focus into a frame without taking it from the
      // page's element that had it (a window's own element, a field) when
      // the move is not to an element in the frame: a click on the page's
      // text, or the page's own `window.focus()`. The page then still
      // names that element as its active one, though the keys go to the
      // frame, and nothing here could tell. Hew still has the focus when
      // it went to one of its frames: the element loses it, as in other
      // browsers, and the frame shows as the active element. Listened for
      // before any frame's own window blur, which then sees the entry.
      window.addEventListener(
        'blur',
        (ev) => {
          if (ev.target instanceof Node || !document.hasFocus()) return
          const stale = document.activeElement
          if (stale instanceof HTMLElement && stale !== document.body && !(stale instanceof HTMLIFrameElement)) stale.blur()
        },
        true,
      )
      window.addEventListener(
        'keydown',
        (ev) => {
          if (ev.key === 'Tab') tab = eventTrust.trusted(ev) ? { ev, at: performance.now() } : null
        },
        true,
      )
      window.addEventListener(
        'keyup',
        (ev) => {
          if (ev.key === 'Tab') tab = null
        },
        true,
      )
      window.addEventListener(
        'blur',
        (ev) => {
          if (!(ev.target instanceof Node) && !(document.activeElement instanceof HTMLIFrameElement)) tab = null
        },
        true,
      )
      document.addEventListener(
        'focusin',
        (ev) => {
          if (!(ev.target instanceof HTMLIFrameElement)) tab = null
        },
        true,
      )
      document.addEventListener(
        'focusout',
        (ev) => {
          left = ev.target instanceof Element ? ev.target : null
          leftAt = performance.now()
        },
        true,
      )
    },
    /** Whether the person's Tab is what moved the focus now; it explains
     *  this one move only. */
    takeTab(): boolean {
      const t = tab
      tab = null
      return t !== null && !t.ev.defaultPrevented && performance.now() - t.at <= TAB_MS
    },
    /** The element the focus left in this same moment, if any. */
    previous: (): Element | null => (performance.now() - leftAt <= 50 ? left : null),
  }
})()

/** Input types that take no typed text: a focused one does not own the keys. */
const KEYLESS_INPUTS = new Set(['button', 'checkbox', 'radio', 'range', 'color', 'file', 'submit', 'reset', 'image', 'hidden'])

/**
 * Whether Hew's own page holds the keyboard now (CB-RULINGS R48): the focus
 * is in one of Hew's text fields (an `input` that takes text, a `textarea`,
 * a `select`, an editable element) or in a Hew dialog that owns the keyboard
 * (`aria-modal="true"`); or one of those had it and no act of the person's
 * has moved it since (a page taking the focus first shows as the field
 * losing it to nothing); or a Hew dialog that owns the keyboard is open and
 * no plugin frame has the focus. Plugin frames are then inert whatever the
 * pointer does.
 */
export function hewOwnsKeys(): boolean {
  return inputGate.keysHeld()
}

/** Whether `a`, one of Hew's page's elements, owns the keys when it has the
 *  focus: `hewOwnsKeys` for an element that may have just lost it. */
function ownsKeys(a: Element | null): boolean {
  if (!(a instanceof HTMLElement) || a instanceof HTMLIFrameElement || a === document.body || !a.isConnected) return false
  if (!rendered(a)) return false
  if (a.closest('[aria-modal="true"]') !== null) return true
  if (a instanceof HTMLTextAreaElement || a instanceof HTMLSelectElement) return true
  if (a instanceof HTMLInputElement) return !KEYLESS_INPUTS.has(a.type)
  return a.isContentEditable
}

/** Whether `a` is on screen at all: a field hidden while it has the focus
 *  loses it without a `focusout`, so it must stop holding the keyboard. */
function rendered(a: HTMLElement): boolean {
  if (getComputedStyle(a).visibility === 'hidden') return false
  for (let e: Element | null = a; e !== null; e = e.parentElement) {
    if (getComputedStyle(e).display === 'none') return false
  }
  return true
}

/** The Hew dialogs open now that own the keyboard. */
const openModals = (): NodeListOf<Element> => document.querySelectorAll('[aria-modal="true"]')

/** One plugin window frame under the input gate. */
interface Gated {
  frame: HTMLIFrameElement
  /** The focus last came into the frame while it was inert, or while Hew
   *  held the keyboard: the page took it, which no act of the person's
   *  can do. */
  enteredInert: boolean
  /** And a Hew text field or dialog had the keyboard just before (R50). */
  enteredTyping: boolean
  /** The pointer is over the window now. */
  hover: boolean
  /** Hew's own page element the frame sits in, inside the window. */
  mount: HTMLElement
  update(): void
  /** A real press outside the window: the window gives up the focus. */
  pressedOutside(): void
  /** A Hew dialog that owns the keyboard has just opened: a frame with the
   *  focus gives it up. */
  evict(dialog: Element): void
  /** The page took the focus from another window that had just taken it
   *  from Hew's typing (`back` is where it goes back to). */
  takenFrom(back: Element | null): void
}

/**
 * R48: a plugin window's frame is `inert`, so its page cannot take the
 * focus at all, except while the person is using the window: the pointer
 * is over it, or the focus is in it (the person clicked in it, tabbed into
 * it, or Hew moved it there in answer to the person), until a press
 * outside or a Tab out takes it away, or Escape, which the window's boot
 * script hands back to Hew. While Hew owns the keyboard (`hewOwnsKeys`)
 * every frame is inert whatever the pointer does, and a Hew dialog that
 * owns the keyboard takes the focus out of a frame when it opens. A
 * person's Tab, from anywhere but a Hew text field or dialog, opens the
 * frames for the move it makes, so a Tab can still reach a window.
 *
 * Who holds the keyboard does not hang on the order the browser reports a
 * page's own move in: a field that loses the focus to nothing keeps the
 * keyboard (`holder`) until the focus settles on one of Hew's elements or
 * on none, or the person moves it, so neither the focusout that comes
 * first nor the stale element WebKit blurs (`focusTrail`) opens a frame.
 *
 * The page-wide listeners are installed once, for every frame.
 */
const inputGate = (() => {
  const gated = new Set<Gated>()
  let installed = false
  /** A person's Tab is moving the focus now. */
  let tabbing = false
  let tabTimer: ReturnType<typeof setTimeout> | null = null
  /** The Hew field or dialog that last had the keyboard, until an act of
   *  the person's or the focus settling elsewhere in Hew says otherwise. */
  let holder: Element | null = null
  let settleTimer: ReturnType<typeof setTimeout> | null = null
  /** The keyboard-owning dialogs seen open, so one that opens is new. */
  let seenModals = new WeakSet<Element>()
  let modalWatch: MutationObserver | null = null
  const isGatedFrame = (a: Element | null): boolean => {
    for (const g of gated) if (g.frame === a) return true
    return false
  }
  const keysHeld = (): boolean => {
    const a = document.activeElement
    if (ownsKeys(a) || ownsKeys(holder)) return true
    // An open dialog owns the keyboard while no frame has the focus; one
    // that opened while a frame had it took the focus out (`evict`).
    return !(a instanceof HTMLIFrameElement) && openModals().length > 0
  }
  const updateAll = (): void => {
    hoverAtRest()
    for (const g of gated) g.update()
  }
  /** Where the focus is now is where the keyboard is: unless it is in one
   *  of the plugin frames, which a page can have taken. */
  const settle = (): void => {
    if (settleTimer !== null) clearTimeout(settleTimer)
    settleTimer = null
    const a = document.activeElement
    if (isGatedFrame(a)) return
    holder = ownsKeys(a) ? a : null
    updateAll()
  }
  const settleSoon = (): void => {
    if (settleTimer !== null) clearTimeout(settleTimer)
    settleTimer = setTimeout(settle, SETTLE_MS)
  }
  const endTab = (): void => {
    if (!tabbing) return
    tabbing = false
    if (tabTimer !== null) clearTimeout(tabTimer)
    tabTimer = null
    updateAll()
  }
  /** Whether `target` is in `g`'s plugin window: its frame area, or Hew's
   *  title strip and border around it. */
  const inWindow = (g: Gated, target: EventTarget | null): boolean =>
    target instanceof Node && (g.mount.closest('[data-plugin-window]') ?? g.mount).contains(target)
  const pointerAt = (target: EventTarget | null): void => {
    for (const g of gated) setHover(g, inWindow(g, target))
  }
  const setHover = (g: Gated, over: boolean): void => {
    if (over === g.hover) return
    g.hover = over
    g.update()
  }
  /** Where the pointer last was over the page, or null once it has left.
   *  A window that opens, moves, resizes or comes to the front under a
   *  pointer that does not move is found from here (R48's first condition
   *  then holds without a move): the browser
   *  reports no pointer event for it, and the press would otherwise land on
   *  the shield. */
  let at: { x: number; y: number } | null = null
  /** Re-reads which windows the pointer is over, from its last place. */
  const hoverAtRest = (): void => {
    if (at === null || typeof document.elementFromPoint !== 'function') return
    const under = document.elementFromPoint(at.x, at.y)
    for (const g of gated) setHover(g, under !== null && inWindow(g, under))
  }
  /** Watches the page for a window moving, resizing or coming to the front
   *  (their position is a style, and an opened one is a new node). */
  let placeWatch: MutationObserver | null = null
  /** Dialogs that own the keyboard, seen as they open (F3: one can open
   *  without taking the focus, from a native menu). */
  const watchModals = (): void => {
    const fresh: Element[] = []
    for (const d of openModals()) {
      if (seenModals.has(d)) continue
      seenModals.add(d)
      fresh.push(d)
    }
    if (fresh.length > 0) for (const g of gated) g.evict(fresh[0])
    updateAll()
  }
  const install = (): void => {
    if (installed) return
    installed = true
    // Where the focus is decides first; each of these can change it.
    document.addEventListener('focusin', (ev) => {
      if (!(ev.target instanceof HTMLIFrameElement)) {
        endTab()
        holder = ownsKeys(ev.target as Element) ? (ev.target as Element) : null
      }
      updateAll()
    }, true)
    // The field losing the focus keeps the keyboard until the focus has
    // settled: a page taking it shows here before the window's blur does.
    document.addEventListener('focusout', () => {
      settleSoon()
      updateAll()
    }, true)
    window.addEventListener('blur', (ev) => {
      if (ev.target instanceof Node) return
      // What had the keys just before: in WebKit still the active element,
      // elsewhere the element the focus left in this same moment, and in
      // either the field that held the keyboard.
      const typing = keysHeld() || ownsKeys(focusTrail.previous())
      for (const g of gated) {
        const entered = document.activeElement === g.frame
        g.enteredInert = entered && (g.frame.hasAttribute('inert') || typing)
        g.enteredTyping = entered && typing
      }
      if (document.activeElement instanceof HTMLIFrameElement) endTab()
      updateAll()
    }, true)
    window.addEventListener('focus', (ev) => {
      if (!(ev.target instanceof Node)) updateAll()
    }, true)
    // The pointer: Hew's page hears it only outside an open frame, so the
    // last place it heard it is where the pointer is. A finger lifted from
    // the glass is not the pointer leaving: a tap's own compatibility
    // mousedown comes after it, and must find the window open (F4).
    for (const name of ['pointerover', 'pointermove', 'pointerdown', 'mousedown'] as const) {
      window.addEventListener(
        name,
        (ev) => {
          at = { x: ev.clientX, y: ev.clientY }
          pointerAt(ev.target)
        },
        true,
      )
    }
    // A real press outside a window ends its hold on the focus, even where
    // the press itself moves no focus (the viewport's canvas); and it is
    // the person's own move of the keyboard, wherever it lands.
    for (const name of ['pointerdown', 'mousedown'] as const) {
      window.addEventListener(
        name,
        (ev) => {
          if (!eventTrust.trusted(ev)) return
          for (const g of gated) if (!inWindow(g, ev.target)) g.pressedOutside()
          settleSoon()
        },
        true,
      )
    }
    window.addEventListener('pointerout', (ev) => {
      if (ev.relatedTarget === null && ev.pointerType !== 'touch') {
        at = null
        pointerAt(null)
      }
    }, true)
    document.addEventListener('mouseleave', () => {
      at = null
      pointerAt(null)
    })
    // A Tab opens the frames for its own move, before the browser makes it.
    window.addEventListener('keydown', (ev) => {
      if (ev.key !== 'Tab' || !eventTrust.trusted(ev) || keysHeld()) return
      tabbing = true
      if (tabTimer !== null) clearTimeout(tabTimer)
      tabTimer = setTimeout(endTab, TAB_MS)
      updateAll()
    }, true)
    window.addEventListener('keyup', (ev) => {
      if (ev.key === 'Tab') endTab()
    }, true)
  }
  return {
    add(g: Gated): void {
      install()
      if (gated.size === 0) {
        // Dialogs already open are not new.
        seenModals = new WeakSet()
        for (const d of openModals()) seenModals.add(d)
        modalWatch = new MutationObserver(watchModals)
        modalWatch.observe(document.documentElement, { subtree: true, childList: true, attributes: true, attributeFilter: ['aria-modal'] })
        placeWatch = new MutationObserver(hoverAtRest)
        placeWatch.observe(document.body, { subtree: true, childList: true, attributes: true, attributeFilter: ['style'] })
      }
      gated.add(g)
      hoverAtRest()
      // The field that has the keyboard now holds it.
      if (holder === null && ownsKeys(document.activeElement)) holder = document.activeElement
    },
    remove(g: Gated): void {
      gated.delete(g)
      if (gated.size === 0) {
        modalWatch?.disconnect()
        modalWatch = null
        placeWatch?.disconnect()
        placeWatch = null
      }
    },
    tabbing: (): boolean => tabbing,
    keysHeld,
    /** The gated frame `frame` is, if any. */
    gatedFor(frame: Element): Gated | null {
      for (const g of gated) if (g.frame === frame) return g
      return null
    },
    /** Whether a Hew field or dialog has or holds the keyboard, with a
     *  plugin frame the active element: an open keyboard-owning dialog
     *  counts, as the frame did not take the focus out of it by any act. */
    typingHeld: (): boolean => ownsKeys(holder) || ownsKeys(focusTrail.previous()) || openModals().length > 0,
    /** The field or dialog that held the keyboard, if it still could. */
    holder: (): Element | null => (ownsKeys(holder) ? holder : null),
    /** Hew moved the focus into a frame in answer to the person: no field
     *  holds the keyboard now. */
    release(): void {
      holder = null
      if (settleTimer !== null) clearTimeout(settleTimer)
      settleTimer = null
    },
  }
})()

export interface SurfaceFrameOptions {
  /** How long the frame has to say it is ready. */
  handshakeMs: number
  /** What the frame is called: the window's title, cleaned. */
  title: string
  /** Called once if the frame loads a second document: its page
   *  navigated, and its host port went with the first one. */
  onLoadAgain(): void
}

/**
 * Creates a plugin window's frame under `mount`: visible and focusable,
 * sandboxed to scripts alone, running the same boot script as a realm in
 * its surface mode. Resolves with the frame's port once the boot script
 * has taken it; rejects with `handshake_timeout` (and removes the frame)
 * when it never says ready.
 */
export function createSurfaceFrame(mount: HTMLElement, opts: SurfaceFrameOptions): Promise<SurfaceFrame> {
  const nonce = makeNonce()
  const frame = document.createElement('iframe')
  frame.setAttribute('sandbox', 'allow-scripts')
  frame.setAttribute('referrerpolicy', 'no-referrer')
  frame.setAttribute('title', opts.title)
  frame.style.cssText = 'display:block;width:100%;height:100%;border:0'
  let loads = 0
  let removed = false
  let told = false
  frame.addEventListener('load', () => {
    loads++
    if (loads > 1 && !told && !removed) {
      told = true
      opts.onLoadAgain()
    }
  })
  frame.srcdoc = realmSrcdoc(nonce, 'surface')
  // R48: inert from the start; the gate below opens it while the person is
  // using the window. While it is inert this element of Hew's lies over it
  // and takes the pointer.
  frame.setAttribute('inert', '')
  const shield = document.createElement('div')
  shield.setAttribute('data-plugin-window-shield', '')
  shield.style.cssText = 'position:absolute;left:0;top:0;right:0;bottom:0;background:transparent'
  if (mount.style.position === '') mount.style.position = 'relative'
  mount.appendChild(frame)
  mount.appendChild(shield)
  // R40: the focus coming into the frame shows in the page as its window's
  // blur with the frame as the active element.
  focusTrail.install()
  let onEnter: ((why: FocusEntry) => void) | null = null
  let before: Element | null = null
  /** Whether the focus is in the frame as far as the guard knows: an
   *  entry while it is, is no entry. */
  let inside = false
  /** When Hew's own code last called the frame's `focus()`. */
  let hostMoveAt = -Infinity
  let hostMoving = false
  // Hew's code (a sheet giving the focus back, a dialog closing) moves the
  // focus into the frame through this element's own `focus`; the page in
  // the frame cannot reach it.
  const nativeFocus = HTMLElement.prototype.focus
  /** The frame's port once its handshake is done: the boot script is told
   *  over it whether the window is open to input (R50). */
  let hostPort: MessagePort | null = null
  /** What the boot script was last told; null when it must be told again. */
  let toldOpen: boolean | null = null
  const tell = (open: boolean): void => {
    if (hostPort === null || toldOpen === open) return
    toldOpen = open
    try {
      hostPort.postMessage({ t: 'input', open })
    } catch {
      /* the frame has gone */
    }
  }
  const gate: Gated = {
    frame,
    enteredInert: false,
    enteredTyping: false,
    hover: false,
    mount,
    update(): void {
      if (removed) return
      const open = hostMoving || (!hewOwnsKeys() && (gate.hover || inputGate.tabbing() || document.activeElement === frame))
      // Hew's own move opens the frame for that call alone: the page hears
      // of the state it leaves.
      if (!hostMoving) tell(open)
      if (open === !frame.hasAttribute('inert')) return
      if (open) {
        frame.removeAttribute('inert')
        shield.style.display = 'none'
      } else {
        frame.setAttribute('inert', '')
        shield.style.display = 'block'
      }
    },
    pressedOutside(): void {
      if (removed || document.activeElement !== frame) return
      frame.blur()
      if (document.activeElement === frame) window.focus()
      gate.update()
    },
    takenFrom(back: Element | null): void {
      if (removed || inside || document.activeElement !== frame) return
      before = back
      taken(true)
    },
    evict(dialog: Element): void {
      if (removed || hostMoving || document.activeElement !== frame) return
      frame.blur()
      if (document.activeElement === frame) window.focus()
      inside = false
      // To the dialog where it can take the focus; else Hew's page, where
      // the open dialog owns the keys.
      if (dialog instanceof HTMLElement && dialog.isConnected) dialog.focus({ preventScroll: true })
      gate.update()
    },
  }
  Object.defineProperty(frame, 'focus', {
    configurable: true,
    value(this: HTMLIFrameElement, options?: FocusOptions): void {
      // A frame that has the focus gets no entry from this call.
      if (document.activeElement !== this) hostMoveAt = performance.now()
      hostMoving = true
      // Hew's own move opens the frame first: an inert one takes no focus.
      gate.update()
      try {
        nativeFocus.call(this, options)
        // Hew moves the focus into a frame only in answer to the person:
        // the keyboard is the window's now, not the field's it left.
        if (document.activeElement === this) inputGate.release()
      } finally {
        hostMoving = false
        // Nor does one the focus did not move into.
        if (document.activeElement !== this) hostMoveAt = -Infinity
        gate.update()
      }
    },
  })
  // R48: a press on the inert window, with Hew's field or dialog holding the
  // keyboard, lands here. It moves the focus out of Hew's field and into the
  // window, and is not delivered to the page; the next press is. The boot
  // script is told where it was, after the word that the window is open, and
  // gives the text field there the keyboard.
  shield.addEventListener('mousedown', (ev) => {
    if (removed || !eventTrust.trusted(ev) || ev.button !== 0) return
    ev.preventDefault()
    const held = document.activeElement
    if (held instanceof HTMLElement && held !== document.body && !(held instanceof HTMLIFrameElement)) held.blur()
    frame.focus()
    if (hostPort === null || toldOpen !== true) return
    const at = frame.getBoundingClientRect()
    try {
      hostPort.postMessage({ t: 'press_at', x: ev.clientX - at.left, y: ev.clientY - at.top })
    } catch {
      /* the frame has gone */
    }
  })
  inputGate.add(gate)
  gate.update()
  const why = (): FocusEntry => {
    const host = hostMoving || performance.now() - hostMoveAt <= HOST_MOVE_MS
    hostMoveAt = -Infinity
    const tab = focusTrail.takeTab()
    return host ? 'host' : tab ? 'tab' : 'page'
  }
  /** The element to give the focus back to: the one the focus left in
   *  this same moment, unless that was another frame, else the field that
   *  held the keyboard when the focus went to nothing first. */
  const leftFor = (): Element | null => {
    const prev = focusTrail.previous()
    return (prev instanceof HTMLIFrameElement ? null : prev) ?? inputGate.holder()
  }
  /** The page took the focus (R48), from Hew's typing or not: it goes back
   *  as soon as the move into the frame is over. */
  const taken = (typing: boolean): void => {
    gate.enteredInert = false
    gate.enteredTyping = false
    inside = true
    setTimeout(giveBack, 0)
    onEnter?.(typing ? 'typing' : 'inert')
  }
  const onWindowBlur = (ev: FocusEvent): void => {
    // The window's own event; an element's blur passes here on its way in.
    if (ev.target instanceof Node || removed) return
    const now = document.activeElement === frame
    if (now && !inside) {
      before = leftFor()
      const host = hostMoving || performance.now() - hostMoveAt <= HOST_MOVE_MS
      if (gate.enteredInert && !host) {
        // R48: no act of the person's reaches an inert frame, nor one
        // while Hew holds the keyboard, so the page took the focus. R50:
        // taken from a Hew text field or dialog, it is counted, wherever
        // the pointer is and whatever the person last pressed.
        taken(gate.enteredTyping)
        return
      }
      onEnter?.(why())
    }
    inside = now
  }
  /** Puts the focus back where it was before it came into the frame. */
  function restore(): void {
    if (removed || document.activeElement !== frame) return
    restoreNow()
  }
  /** `restore` for a focus the page took: also where the frame, made inert
   *  again, has already dropped it to Hew's page. */
  function giveBack(): void {
    const a = document.activeElement
    if (removed) return
    // Another window's page took the focus straight from this one, which
    // Hew's window does not see (it has no focus left to lose): that is a
    // page taking it from Hew's typing too, and goes back the same way.
    if (a instanceof HTMLIFrameElement && a !== frame) {
      // Nor does Hew's page hear the focus leave this frame (Chromium fires
      // no focusin or focusout on a frame element for a move between
      // frames): it is out, so a take back from the other is an entry.
      left()
      const other = inputGate.gatedFor(a)
      if (other !== null && inputGate.typingHeld()) other.takenFrom(before)
      before = null
      return
    }
    if (a !== frame && a !== null && a !== document.body) return
    restoreNow()
  }
  function restoreNow(): void {
    const back = before
    before = null
    if (back !== null && back !== frame && back.isConnected && back instanceof HTMLElement) back.focus({ preventScroll: true })
    if (document.activeElement === frame) {
      frame.blur()
      window.focus()
    }
    // With Hew in the background no window focus event says so.
    if (document.activeElement !== frame) inside = false
  }
  /** The focus has left the frame: no entry still to come is Hew's. */
  const left = (): void => {
    inside = false
    if (document.activeElement !== frame) hostMoveAt = -Infinity
    // The boot script closes its gate when its window loses the focus: one
    // that was told the window is open is told again where it stands.
    if (toldOpen === true) {
      toldOpen = null
      gate.update()
    }
  }
  const onWindowFocus = (ev: FocusEvent): void => {
    if (!(ev.target instanceof Node)) left()
  }
  // The focus can leave the frame for one of the page's elements with no
  // window focus event: while Hew is in the background.
  const onPageFocus = (ev: FocusEvent): void => {
    if (ev.target !== frame) left()
  }
  window.addEventListener('blur', onWindowBlur, true)
  window.addEventListener('focus', onWindowFocus, true)
  document.addEventListener('focusin', onPageFocus, true)
  const remove = (refocus = false): void => {
    if (removed) return
    removed = true
    inputGate.remove(gate)
    window.removeEventListener('blur', onWindowBlur, true)
    window.removeEventListener('focus', onWindowFocus, true)
    document.removeEventListener('focusin', onPageFocus, true)
    // R50: a plugin stopped for taking the focus from the person's field
    // gives it back there, once the move that brought it in is over. Any
    // other removal leaves the focus to the browser.
    const a = document.activeElement
    const back = refocus && (a === frame || a === null || a === document.body) ? before : null
    frame.remove()
    shield.remove()
    if (back instanceof HTMLElement) {
      setTimeout(() => {
        const a = document.activeElement
        // WebKit leaves no element of Hew's page focused when the frame
        // that had the focus goes, and another window's page can take it
        // from there, unseen: Hew's window has no focus left to lose. That
        // is a page taking it from the person's typing too.
        const other = a instanceof HTMLIFrameElement ? inputGate.gatedFor(a) : null
        if (other !== null) other.takenFrom(back)
        else if (back.isConnected && (a === null || a === document.body)) back.focus({ preventScroll: true })
      }, 0)
    }
  }
  return handshake(frame, nonce, opts.handshakeMs, remove).then((port) => {
    carryGesture(frame, port)
    hostPort = port
    tell(!frame.hasAttribute('inert'))
    return surfaceFrame(port)
  })

  function surfaceFrame(port: MessagePort): SurfaceFrame {
    return {
      frame,
      port,
      focused: () => !removed && document.activeElement === frame,
      blur() {
        if (removed) return
        frame.blur()
        // The page's own window takes the keys again.
        window.focus()
        if (document.activeElement !== frame) inside = false
      },
      onFocusEnter(fn) {
        onEnter = fn
      },
      restoreFocus: restore,
      remove(refocus?: boolean) {
        port.onmessage = null
        port.close()
        remove(refocus === true)
      },
    }
  }
}
