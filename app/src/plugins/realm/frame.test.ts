// @vitest-environment jsdom
import { readFileSync } from 'node:fs'
import { createHash } from 'node:crypto'
import { join } from 'node:path'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { requiresPreview } from '../../test/requiresPreview'
import { REALM_CSP as PROBE_REALM_CSP } from '../probe/realm'
import { BOOT_HASH_LITERAL as PROBE_HASH } from '../probe/bootProbe'
import { BOOT_HASH, BOOT_SOURCE, REALM_CSP, SURFACE_CSP, createRealmFrame, createSurfaceFrame, eventTrust, makeNonce, realmSrcdoc } from './frame'

const NONCE = 'abcdef0123456789abcdef0123456789'

describe('realmSrcdoc', () => {
  beforeEach((ctx) => requiresPreview(ctx, 'plugins'))
  const doc = realmSrcdoc(NONCE)

  it('holds exactly one script, the committed boot script byte for byte', () => {
    expect(doc.match(/<script/g)).toHaveLength(1)
    const start = doc.indexOf('<script>') + '<script>'.length
    const script = doc.slice(start, doc.lastIndexOf('</script>'))
    expect(script).toBe(BOOT_SOURCE)
    const file = readFileSync(join(process.cwd(), 'src/plugins/boot/boot-1.js'))
    expect(Buffer.from(script, 'utf8').equals(file)).toBe(true)
    expect(createHash('sha256').update(file).digest('base64')).toBe(BOOT_HASH)
  })

  it("carries the probe's realm policy verbatim, with this boot script's hash", () => {
    expect(REALM_CSP).toBe(PROBE_REALM_CSP.replace(PROBE_HASH, BOOT_HASH))
    expect(doc.indexOf(`<meta http-equiv="Content-Security-Policy" content="${REALM_CSP}">`)).toBeLessThan(doc.indexOf('<script>'))
  })

  it('puts the nonce only in its meta element, and nothing per instance in the script', () => {
    expect(doc.split(NONCE)).toHaveLength(2)
    expect(doc).toContain(`<meta name="hew-nonce" content="${NONCE}">`)
    expect(doc).toContain('<meta name="hew-realm" content="background">')
    expect(BOOT_SOURCE).not.toMatch(/[0-9a-f]{32}/)
  })

  it('takes only a 32-digit hex nonce', () => {
    expect(() => realmSrcdoc('"><script>x</script>')).toThrow()
    expect(makeNonce()).toMatch(/^[0-9a-f]{32}$/)
    expect(makeNonce()).not.toBe(makeNonce())
  })
})

describe('createRealmFrame', () => {
  beforeEach((ctx) => requiresPreview(ctx, 'plugins'))
  afterEach(() => {
    vi.useRealTimers()
    document.body.innerHTML = ''
  })

  it('makes a frame sandboxed to scripts alone', () => {
    const mount = document.createElement('div')
    document.body.appendChild(mount)
    void createRealmFrame(mount, { handshakeMs: 10, onNavigate: () => {} }).catch(() => {})
    const frame = mount.querySelector('iframe')!
    expect(frame.getAttribute('sandbox')).toBe('allow-scripts')
    expect(frame.srcdoc).toContain(BOOT_SOURCE)
  })

  it('rejects handshake_timeout and removes the frame when it never says ready', async () => {
    vi.useFakeTimers()
    const mount = document.createElement('div')
    document.body.appendChild(mount)
    const p = createRealmFrame(mount, { handshakeMs: 5_000, onNavigate: () => {} })
    const expectation = expect(p).rejects.toThrow('handshake_timeout')
    await vi.advanceTimersByTimeAsync(5_001)
    await expectation
    expect(mount.querySelector('iframe')).toBeNull()
  })

  it("ignores a ready message from another window, another origin, or with the wrong nonce", async () => {
    vi.useFakeTimers()
    const mount = document.createElement('div')
    document.body.appendChild(mount)
    const p = createRealmFrame(mount, { handshakeMs: 1_000, onNavigate: () => {} })
    const frame = mount.querySelector('iframe')!
    const nonce = /hew-nonce" content="([0-9a-f]{32})"/.exec(frame.srcdoc)![1]
    const post = vi.spyOn(frame.contentWindow!, 'postMessage')
    // The page itself, with the right nonce.
    window.dispatchEvent(new MessageEvent('message', { data: { hew: 'ready', nonce }, source: window, origin: 'null' }))
    // The frame, with a wrong nonce.
    window.dispatchEvent(new MessageEvent('message', { data: { hew: 'ready', nonce: NONCE }, source: frame.contentWindow, origin: 'null' }))
    // The frame, with the nonce, from a real origin (it navigated somewhere).
    window.dispatchEvent(new MessageEvent('message', { data: { hew: 'ready', nonce }, source: frame.contentWindow, origin: 'https://example.com' }))
    expect(post).not.toHaveBeenCalled()
    const expectation = expect(p).rejects.toThrow('handshake_timeout')
    await vi.advanceTimersByTimeAsync(1_001)
    await expectation
  })

  it('hands the frame a control port once it says ready with its nonce', async () => {
    const mount = document.createElement('div')
    document.body.appendChild(mount)
    const p = createRealmFrame(mount, { handshakeMs: 1_000, onNavigate: () => {} })
    const frame = mount.querySelector('iframe')!
    const nonce = /hew-nonce" content="([0-9a-f]{32})"/.exec(frame.srcdoc)![1]
    const post = vi.spyOn(frame.contentWindow!, 'postMessage').mockImplementation(() => {})
    window.dispatchEvent(new MessageEvent('message', { data: { hew: 'ready', nonce }, source: frame.contentWindow, origin: 'null' }))
    const realm = await p
    expect(post).toHaveBeenCalledTimes(1)
    const [message, target, transfer] = post.mock.calls[0] as unknown as [unknown, string, Transferable[]]
    expect(message).toEqual({ hew: 'port', nonce })
    expect(target).toBe('*')
    expect(transfer).toHaveLength(1)
    realm.remove()
    expect(mount.querySelector('iframe')).toBeNull()
  })
})

describe('the surface document (C8)', () => {
  beforeEach((ctx) => requiresPreview(ctx, 'plugins'))

  it("is the background's, but for the hew-realm value, worker-src (R47) and Trusted Types", () => {
    const background = realmSrcdoc(NONCE)
    const surface = realmSrcdoc(NONCE, 'surface')
    expect(background).toContain('<meta name="hew-realm" content="background">')
    expect(surface).toBe(
      background
        .replace('<meta name="hew-realm" content="background">', '<meta name="hew-realm" content="surface">')
        .replace('worker-src blob:;', "worker-src 'none';")
        .replace("webrtc 'block'\"", "webrtc 'block'; require-trusted-types-for 'script'; trusted-types default\""),
    )
    expect(SURFACE_CSP).toContain("worker-src 'none';")
    expect(SURFACE_CSP).not.toContain('worker-src blob:')
    expect(realmSrcdoc(NONCE, 'background')).toBe(background)
  })

  it("blocks WebRTC in both frame kinds (R46)", () => {
    for (const kind of ['background', 'surface'] as const) expect(realmSrcdoc(NONCE, kind)).toContain("webrtc 'block'")
  })

  it('takes no other realm kind', () => {
    expect(() => realmSrcdoc(NONCE, '"><script>x</script>' as never)).toThrow()
    expect(() => realmSrcdoc(NONCE, 'panel' as never)).toThrow()
  })
})

describe('createSurfaceFrame', () => {
  beforeEach((ctx) => requiresPreview(ctx, 'plugins'))
  // "In the same moment" is measured on `performance.now()` (R40). The
  // clock stands still within a case, so a busy machine cannot stretch one
  // moment past it, and jumps between cases, so nothing carries over.
  let clock = 0
  beforeEach(() => {
    clock = Math.max(clock, performance.now()) + 10_000
    vi.spyOn(performance, 'now').mockReturnValue(clock)
  })
  afterEach(() => {
    vi.useRealTimers()
    document.body.innerHTML = ''
  })

  const make = (over: Partial<{ handshakeMs: number; title: string; onLoadAgain(): void }> = {}) => {
    const mount = document.createElement('div')
    document.body.appendChild(mount)
    const made = createSurfaceFrame(mount, { handshakeMs: 1_000, title: 'Parts', onLoadAgain: () => {}, ...over })
    made.catch(() => {})
    return { mount, made, frame: mount.querySelector('iframe')! }
  }

  const answer = (frame: HTMLIFrameElement): void => {
    const nonce = /hew-nonce" content="([0-9a-f]{32})"/.exec(frame.srcdoc)![1]
    window.dispatchEvent(new MessageEvent('message', { data: { hew: 'ready', nonce }, source: frame.contentWindow, origin: 'null' }))
  }

  it('makes a visible, focusable, titled frame sandboxed to scripts alone', () => {
    const { frame } = make({ title: 'Parts <list> "1"' })
    expect(frame.getAttribute('sandbox')).toBe('allow-scripts')
    expect(frame.getAttribute('referrerpolicy')).toBe('no-referrer')
    expect(frame.getAttribute('title')).toBe('Parts <list> "1"')
    for (const attribute of ['allow', 'src', 'aria-hidden', 'tabindex']) expect(frame.hasAttribute(attribute), attribute).toBe(false)
    expect(frame.style.visibility).not.toBe('hidden')
    expect(frame.style.display).not.toBe('none')
    expect(frame.style.width).not.toMatch(/^0(px)?$/)
    expect(frame.style.height).not.toMatch(/^0(px)?$/)
    expect(frame.srcdoc).toContain('<meta name="hew-realm" content="surface">')
    expect(frame.srcdoc).toContain(BOOT_SOURCE)
  })

  it('hands the frame one port once it says ready with its nonce, and removes the frame on remove', async () => {
    const { mount, made, frame } = make()
    const post = vi.spyOn(frame.contentWindow!, 'postMessage').mockImplementation(() => {})
    answer(frame)
    const surface = await made
    expect(post).toHaveBeenCalledTimes(1)
    const [message, , transfer] = post.mock.calls[0] as unknown as [{ hew: string }, string, Transferable[]]
    expect(message.hew).toBe('port')
    expect(transfer).toHaveLength(1)
    expect(typeof surface.port.postMessage).toBe('function')
    // A second ready, as a navigated document would send, gets nothing.
    answer(frame)
    expect(post).toHaveBeenCalledTimes(1)
    surface.remove()
    surface.remove()
    expect(mount.querySelector('iframe')).toBeNull()
  })

  // WebKit allows `execCommand` copy and cut only under a user gesture. The
  // native Edit menu's event arrives with one, `window.postMessage` carries it
  // into the frame, and a `MessagePort` message does not.
  for (const command of ['copy', 'cut']) {
    it(`sends the Edit menu's ${command} through the frame's window, at once`, async () => {
      const { made, frame } = make()
      const post = vi.spyOn(frame.contentWindow!, 'postMessage').mockImplementation(() => {})
      answer(frame)
      const surface = await made
      post.mockClear()
      surface.port.postMessage({ t: 'edit', command })
      // Checked without awaiting: a later task has lost the gesture.
      expect(post.mock.calls.map((call) => call[0])).toEqual([expect.objectContaining({ command })])
      surface.remove()
    })
  }

  it("sends the Edit menu's other commands over the port, not the frame's window", async () => {
    const { made, frame } = make()
    let far: MessagePort | undefined
    const post = vi.spyOn(frame.contentWindow!, 'postMessage').mockImplementation(((_: unknown, __: unknown, transfer?: Transferable[]) => {
      far = transfer?.[0] as MessagePort | undefined
    }) as Window['postMessage'])
    answer(frame)
    const surface = await made
    post.mockClear()
    const got: unknown[] = []
    far!.onmessage = (ev) => got.push(ev.data)
    const sent = [
      { t: 'edit', command: 'select_all' },
      { t: 'edit', command: 'paste', text: 'x' },
      { t: 'edit', command: 'undo' },
    ]
    for (const message of sent) surface.port.postMessage(message)
    await vi.waitFor(() => expect(got.filter((m) => (m as { t: string }).t === 'edit')).toEqual(sent))
    expect(post).not.toHaveBeenCalled()
    surface.remove()
  })

  it('rejects handshake_timeout and removes the frame when it never says ready', async () => {
    vi.useFakeTimers()
    const { mount, made } = make({ handshakeMs: 5_000 })
    const expectation = expect(made).rejects.toThrow('handshake_timeout')
    await vi.advanceTimersByTimeAsync(5_001)
    await expectation
    expect(mount.querySelector('iframe')).toBeNull()
  })

  it('says whether it has the focus, and gives it back to the page when told to', async () => {
    const { made, frame } = make()
    vi.spyOn(frame.contentWindow!, 'postMessage').mockImplementation(() => {})
    answer(frame)
    const surface = await made
    const elsewhere = document.createElement('input')
    document.body.appendChild(elsewhere)
    elsewhere.focus()
    expect(surface.focused()).toBe(false)
    frame.focus()
    expect(document.activeElement).toBe(frame)
    expect(surface.focused()).toBe(true)
    // jsdom does not move the focus when a frame is blurred: that it leaves
    // the frame in a browser is the end-to-end spec's to see.
    const blurred = vi.spyOn(frame, 'blur')
    surface.blur()
    expect(blurred).toHaveBeenCalled()
    elsewhere.focus()
    surface.remove()
    expect(surface.focused()).toBe(false)
  })

  describe('says why the focus came into it (R40)', () => {
    /** A ready surface, Hew's two controls `a` and `b`, and the reasons of
     *  each entry the frame reported. jsdom moves the focus but fires no
     *  window `blur` for a frame, so `enter()` sends the one a browser does.
     *  R48 leaves R40 the case where the frame is open to input while Hew's
     *  focus is on no text field: the pointer rests over the window, and the
     *  controls are buttons. */
    async function watched() {
      const { made, frame, mount } = make()
      vi.spyOn(frame.contentWindow!, 'postMessage').mockImplementation(() => {})
      answer(frame)
      const surface = await made
      const a = document.createElement('button')
      const b = document.createElement('button')
      document.body.append(a, b)
      a.focus()
      mount.dispatchEvent(new PointerEvent('pointerover', { bubbles: true }))
      expect(frame.hasAttribute('inert')).toBe(false)
      const entries: string[] = []
      surface.onFocusEnter((why) => entries.push(why))
      const enter = (): void => void window.dispatchEvent(new FocusEvent('blur'))
      /** The page in the frame takes the focus: not through the element's
       *  own `focus`, which only Hew's page can call. */
      const steal = (): void => {
        HTMLElement.prototype.focus.call(frame)
        enter()
      }
      const tab = (): KeyboardEvent => {
        const ev = new KeyboardEvent('keydown', { key: 'Tab', bubbles: true, cancelable: true })
        document.activeElement!.dispatchEvent(ev)
        return ev
      }
      return { surface, frame, a, b, entries, enter, steal, tab }
    }

    beforeEach(() => {
      // jsdom cannot make a trusted event; the person's Tab is stood in for.
      vi.spyOn(eventTrust, 'trusted').mockReturnValue(true)
    })
    afterEach(() => {
      // Nothing of one case's Tab is left for the next.
      window.dispatchEvent(new KeyboardEvent('keyup', { key: 'Tab' }))
      vi.restoreAllMocks()
    })

    it('a focus the page in the frame took is the page’s', async () => {
      const w = await watched()
      w.steal()
      expect(w.entries).toEqual(['page'])
    })

    it('a focus Hew’s own code gave the frame, as a closing sheet does, is the host’s', async () => {
      const w = await watched()
      w.frame.focus()
      w.enter()
      expect(w.entries).toEqual(['host'])
      // Only that once: the frame's own next steal is its own.
      w.surface.restoreFocus()
      w.steal()
      expect(w.entries).toEqual(['host', 'page'])
    })

    it('a Tab that takes the focus into the frame is the person’s', async () => {
      const w = await watched()
      w.tab()
      // The Tab's own move, in the same moment.
      w.steal()
      expect(w.entries).toEqual(['tab'])
    })

    it('a Tab that moved the focus between two of Hew’s controls does not explain the next entry', async () => {
      const w = await watched()
      w.tab()
      w.b.focus()
      w.steal()
      expect(w.entries).toEqual(['page'])
    })

    it('a Tab whose move Hew prevented does not explain the next entry', async () => {
      const w = await watched()
      w.tab().preventDefault()
      w.steal()
      expect(w.entries).toEqual(['page'])
    })

    it('a focus call on a frame that has the focus explains nothing when the focus then goes straight to another frame', async () => {
      const w = await watched()
      const other = document.createElement('iframe')
      document.body.appendChild(other)
      // Focus going from one frame to another is no event of Hew's page:
      // jsdom's are stopped before anything of Hew's hears them.
      const stop = (ev: Event): void => ev.stopImmediatePropagation()
      const unheard = (move: () => void): void => {
        for (const type of ['focusin', 'focusout']) window.addEventListener(type, stop, true)
        move()
        for (const type of ['focusin', 'focusout']) window.removeEventListener(type, stop, true)
      }
      const toFrame = (): void => unheard(() => HTMLElement.prototype.focus.call(w.frame))
      toFrame()
      w.frame.focus()
      unheard(() => HTMLElement.prototype.focus.call(other))
      toFrame()
      w.enter()
      expect(w.entries).toEqual(['page'])
    })

    it('a focus call on a frame that already has the focus explains no later entry', async () => {
      const w = await watched()
      w.steal()
      // No move, so no entry; the person then clicks one of Hew's controls.
      w.frame.focus()
      w.b.focus()
      w.steal()
      expect(w.entries).toEqual(['page', 'page'])
    })

    it('a focus call whose entry never came explains nothing once the focus has left the frame', async () => {
      const w = await watched()
      w.frame.focus()
      w.b.focus()
      w.steal()
      expect(w.entries).toEqual(['page'])
    })

    it('a focus call that did not move the focus into the frame explains no later entry', async () => {
      const native = HTMLElement.prototype.focus
      let refused = false
      vi.spyOn(HTMLElement.prototype, 'focus').mockImplementation(function (this: HTMLElement, options?: FocusOptions) {
        if (!refused) native.call(this, options)
      })
      // The frame takes the native `focus` as it is when it is made.
      const w = await watched()
      refused = true
      w.frame.focus()
      refused = false
      native.call(w.frame)
      w.enter()
      expect(w.entries).toEqual(['page'])
    })

    it('sees an entry WebKit leaves under the element that had the focus, and puts the focus back there', async () => {
      const w = await watched()
      // WebKit keeps `a` as the active element while the keys go to the
      // frame; once `a` loses the focus it names the frame instead, which
      // is stood in for here.
      vi.spyOn(w.a, 'blur').mockImplementation(() => {
        HTMLElement.prototype.blur.call(w.a)
        HTMLElement.prototype.focus.call(w.frame)
      })
      vi.spyOn(document, 'hasFocus').mockReturnValue(true)
      w.enter()
      expect(document.activeElement).toBe(w.frame)
      expect(w.entries).toEqual(['page'])
      w.surface.restoreFocus()
      expect(document.activeElement).toBe(w.a)
    })

    it('leaves the element its focus when Hew itself loses the focus', async () => {
      const w = await watched()
      const blurred = vi.spyOn(w.a, 'blur')
      vi.spyOn(document, 'hasFocus').mockReturnValue(false)
      w.enter()
      expect(blurred).not.toHaveBeenCalled()
      expect(document.activeElement).toBe(w.a)
      expect(w.entries).toEqual([])
    })

    it('judges each entry again once it has put the focus back, with no window focus between (Hew in the background)', async () => {
      const w = await watched()
      w.steal()
      w.surface.restoreFocus()
      expect(document.activeElement).toBe(w.a)
      w.steal()
      expect(w.entries).toEqual(['page', 'page'])
    })
  })

  describe('is inert unless the person is using its window (R48)', () => {
    async function ready() {
      const { made, frame, mount } = make()
      const post = vi.spyOn(frame.contentWindow!, 'postMessage').mockImplementation(() => {})
      answer(frame)
      const surface = await made
      // The boot script's end of the port: what it is told (R50).
      const far = (post.mock.calls[0] as unknown as [unknown, string, MessagePort[]])[2][0]
      const told: unknown[] = []
      far.onmessage = (ev) => told.push(ev.data)
      const shield = mount.querySelector('[data-plugin-window-shield]') as HTMLElement
      const field = document.createElement('input')
      const button = document.createElement('button')
      const outside = document.createElement('div')
      document.body.append(field, button, outside)
      const entries: string[] = []
      surface.onFocusEnter((why) => entries.push(why))
      const inert = (): boolean => frame.hasAttribute('inert')
      const pointer = (target: Element): void => void target.dispatchEvent(new PointerEvent('pointerover', { bubbles: true }))
      return { surface, frame, mount, shield, field, button, outside, entries, inert, pointer, told, far }
    }
    const delivered = (): Promise<void> => new Promise((r) => setTimeout(r, 30))

    beforeEach(() => {
      vi.spyOn(eventTrust, 'trusted').mockReturnValue(true)
    })
    afterEach(() => {
      window.dispatchEvent(new KeyboardEvent('keyup', { key: 'Tab' }))
      vi.restoreAllMocks()
    })

    it('starts inert, with Hew’s shield over it', async () => {
      const w = await ready()
      expect(w.inert()).toBe(true)
      expect(w.shield.style.display).not.toBe('none')
      expect(w.shield.parentElement).toBe(w.mount)
    })

    it('opens while the pointer is over it, unless Hew’s field holds the keyboard', async () => {
      const w = await ready()
      w.button.focus()
      w.pointer(w.shield)
      expect(w.inert()).toBe(false)
      expect(w.shield.style.display).toBe('none')
      w.pointer(w.outside)
      expect(w.inert()).toBe(true)
      w.field.focus()
      w.pointer(w.shield)
      expect(w.inert()).toBe(true)
    })

    it('is inert while a Hew dialog owns the keyboard, whatever the pointer does', async () => {
      const w = await ready()
      const dialog = document.createElement('div')
      dialog.setAttribute('aria-modal', 'true')
      const inside = document.createElement('button')
      dialog.appendChild(inside)
      document.body.appendChild(dialog)
      inside.focus()
      w.pointer(w.shield)
      expect(w.inert()).toBe(true)
    })

    it('opens for Hew’s own move into it, which then holds it open', async () => {
      const w = await ready()
      w.field.focus()
      w.frame.focus()
      expect(document.activeElement).toBe(w.frame)
      expect(w.inert()).toBe(false)
    })

    it('a press on the shield from Hew’s field takes the focus out of the field and into the window', async () => {
      const w = await ready()
      w.field.focus()
      w.pointer(w.shield)
      expect(w.inert()).toBe(true)
      const press = new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 })
      w.shield.dispatchEvent(press)
      expect(press.defaultPrevented, 'the press is not the page’s').toBe(true)
      expect(document.activeElement).toBe(w.frame)
      expect(w.inert()).toBe(false)
      window.dispatchEvent(new FocusEvent('blur'))
      expect(w.entries).toEqual(['host'])
    })

    it('a real press on the shield says where it was, after the word that the window is open', async () => {
      const w = await ready()
      w.field.focus()
      vi.spyOn(w.frame, 'getBoundingClientRect').mockReturnValue(new DOMRect(100, 50, 300, 200))
      await delivered()
      w.told.length = 0
      w.shield.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0, clientX: 130, clientY: 90 }))
      await delivered()
      expect(w.told).toEqual([
        { t: 'input', open: true },
        { t: 'press_at', x: 30, y: 40 },
      ])
    })

    it('a press the page or a script made says nothing', async () => {
      const w = await ready()
      w.field.focus()
      await delivered()
      w.told.length = 0
      vi.mocked(eventTrust.trusted).mockReturnValue(false)
      w.shield.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 }))
      await delivered()
      expect(w.told).toEqual([])
    })

    it('a real press outside takes the focus out of the window', async () => {
      const w = await ready()
      w.frame.focus()
      const blurred = vi.spyOn(w.frame, 'blur')
      w.outside.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }))
      expect(blurred).toHaveBeenCalled()
    })

    it('a press on Hew’s own strip of the same window is not a press outside it', async () => {
      const w = await ready()
      const win = document.createElement('div')
      win.setAttribute('data-plugin-window', 'com.example.x/main')
      const strip = document.createElement('button')
      document.body.appendChild(win)
      win.append(strip, w.mount)
      w.frame.focus()
      const blurred = vi.spyOn(w.frame, 'blur')
      strip.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }))
      expect(blurred).not.toHaveBeenCalled()
      w.outside.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }))
      expect(blurred).toHaveBeenCalled()
    })

    it('a Tab from anywhere but a Hew field opens it for that move only', async () => {
      const w = await ready()
      w.button.focus()
      w.button.dispatchEvent(new KeyboardEvent('keydown', { key: 'Tab', bubbles: true, cancelable: true }))
      expect(w.inert()).toBe(false)
      window.dispatchEvent(new KeyboardEvent('keyup', { key: 'Tab' }))
      expect(w.inert()).toBe(true)
      w.field.focus()
      w.field.dispatchEvent(new KeyboardEvent('keydown', { key: 'Tab', bubbles: true, cancelable: true }))
      expect(w.inert()).toBe(true)
    })

    it('a focus the page takes past the attribute from Hew’s field goes back at once, reported as taken from typing (R50)', async () => {
      vi.useFakeTimers()
      const w = await ready()
      w.field.focus()
      HTMLElement.prototype.focus.call(w.frame)
      window.dispatchEvent(new FocusEvent('blur'))
      expect(w.entries).toEqual(['typing'])
      vi.advanceTimersByTime(1)
      expect(document.activeElement).toBe(w.field)
    })

    it('a focus taken past the attribute from a Hew dialog is taken from typing too (R50)', async () => {
      vi.useFakeTimers()
      const w = await ready()
      const dialog = document.createElement('div')
      dialog.setAttribute('aria-modal', 'true')
      const inside = document.createElement('button')
      dialog.appendChild(inside)
      document.body.appendChild(dialog)
      inside.focus()
      HTMLElement.prototype.focus.call(w.frame)
      window.dispatchEvent(new FocusEvent('blur'))
      expect(w.entries).toEqual(['typing'])
      vi.advanceTimersByTime(1)
      expect(document.activeElement).toBe(inside)
    })

    it('a focus the page takes from Hew’s field with the pointer over the window is taken from typing, though the field’s focusout comes first (F1)', async () => {
      vi.useFakeTimers()
      const w = await ready()
      w.field.focus()
      w.pointer(w.shield)
      expect(w.inert()).toBe(true)
      // Chromium: the field loses the focus to nothing, then the window blurs
      // with the frame as the active element.
      w.field.blur()
      expect(w.inert(), 'the field still holds the keyboard').toBe(true)
      HTMLElement.prototype.focus.call(w.frame)
      window.dispatchEvent(new FocusEvent('blur'))
      expect(w.entries).toEqual(['typing'])
      vi.advanceTimersByTime(1)
      expect(document.activeElement).toBe(w.field)
      expect(w.inert()).toBe(true)
      // And again, with the pointer still there.
      w.field.blur()
      HTMLElement.prototype.focus.call(w.frame)
      window.dispatchEvent(new FocusEvent('blur'))
      expect(w.entries).toEqual(['typing', 'typing'])
    })

    it('a focus one frame hands straight to another while Hew’s field holds the keyboard is taken from typing too, and goes back to the field (F1)', async () => {
      vi.useFakeTimers()
      const w = await ready()
      const second = make()
      vi.spyOn(second.frame.contentWindow!, 'postMessage').mockImplementation(() => {})
      answer(second.frame)
      const other = await second.made
      const otherEntries: string[] = []
      other.onFocusEnter((why) => otherEntries.push(why))
      w.field.focus()
      HTMLElement.prototype.focus.call(w.frame)
      window.dispatchEvent(new FocusEvent('blur'))
      // No window blur: Hew's window had none left to lose.
      HTMLElement.prototype.focus.call(second.frame)
      expect(w.entries).toEqual(['typing'])
      // Seen when the first frame goes to give the focus back.
      vi.advanceTimersByTime(1)
      expect(otherEntries).toEqual(['typing'])
      vi.advanceTimersByTime(1)
      expect(document.activeElement).toBe(w.field)
    })

    it('a focus two frames hand back and forth, each before the other gives it back, is taken from typing each time, and goes back to the field (F1)', async () => {
      vi.useFakeTimers()
      const w = await ready()
      const second = make()
      vi.spyOn(second.frame.contentWindow!, 'postMessage').mockImplementation(() => {})
      answer(second.frame)
      const other = await second.made
      const otherEntries: string[] = []
      other.onFocusEnter((why) => otherEntries.push(why))
      // Chromium fires no focusin or focusout on a frame element in Hew's
      // page when the focus moves into, out of or between frames.
      const mute = (ev: Event): void => {
        if (ev.target instanceof HTMLIFrameElement) ev.stopImmediatePropagation()
      }
      window.addEventListener('focusin', mute, true)
      window.addEventListener('focusout', mute, true)
      try {
        w.field.focus()
        HTMLElement.prototype.focus.call(w.frame)
        window.dispatchEvent(new FocusEvent('blur'))
        expect(w.entries).toEqual(['typing'])
        // The second page takes it from the first, then the first takes it
        // back before the second gives it back.
        HTMLElement.prototype.focus.call(second.frame)
        vi.advanceTimersToNextTimer()
        expect(otherEntries).toEqual(['typing'])
        HTMLElement.prototype.focus.call(w.frame)
        vi.advanceTimersToNextTimer()
        expect(w.entries).toEqual(['typing', 'typing'])
        vi.runOnlyPendingTimers()
        expect(document.activeElement).toBe(w.field)
      } finally {
        window.removeEventListener('focusin', mute, true)
        window.removeEventListener('focusout', mute, true)
      }
    })

    it('a focus the page takes from Hew’s field is taken from typing on WebKit’s path, where the stale field is blurred inside the window’s blur (F1)', async () => {
      vi.useFakeTimers()
      const w = await ready()
      w.field.focus()
      w.pointer(w.shield)
      // WebKit keeps the field as the active element while the keys go to
      // the frame; once the field loses the focus (focusTrail, the first
      // window blur listener) it names the frame instead, stood in for here.
      vi.spyOn(w.field, 'blur').mockImplementation(() => {
        HTMLElement.prototype.blur.call(w.field)
        HTMLElement.prototype.focus.call(w.frame)
      })
      vi.spyOn(document, 'hasFocus').mockReturnValue(true)
      window.dispatchEvent(new FocusEvent('blur'))
      expect(w.entries).toEqual(['typing'])
      vi.advanceTimersByTime(1)
      expect(document.activeElement).toBe(w.field)
      expect(w.inert()).toBe(true)
    })

    it('the pointer coming over the window while Hew’s field has the keyboard leaves it inert and its page told so (F1)', async () => {
      const w = await ready()
      w.field.focus()
      w.pointer(w.shield)
      w.pointer(w.mount)
      await delivered()
      expect(w.inert()).toBe(true)
      expect(w.told).toEqual([{ t: 'input', open: false }])
    })

    it('a field that loses the focus to nothing of the page’s opens the window under the pointer once the focus has settled (F1)', async () => {
      vi.useFakeTimers()
      const w = await ready()
      w.field.focus()
      w.pointer(w.shield)
      w.field.blur()
      expect(w.inert()).toBe(true)
      vi.advanceTimersByTime(150)
      expect(w.inert()).toBe(false)
    })

    it('a field hidden while it has the keyboard stops holding it, with no focusout to say so', async () => {
      const w = await ready()
      w.field.focus()
      w.pointer(w.shield)
      expect(w.inert()).toBe(true)
      w.field.style.display = 'none'
      w.pointer(w.outside)
      w.pointer(w.shield)
      expect(w.inert()).toBe(false)
    })

    it('a field inside a hidden parent stops holding the keyboard too', async () => {
      const w = await ready()
      const box = document.createElement('div')
      const inner = document.createElement('input')
      box.appendChild(inner)
      document.body.appendChild(box)
      inner.focus()
      w.pointer(w.shield)
      expect(w.inert()).toBe(true)
      box.hidden = true
      w.pointer(w.outside)
      w.pointer(w.shield)
      expect(w.inert()).toBe(false)
    })

    it('the person’s press from the field into the window is Hew’s move, not taken from typing, and the window stays open (F1)', async () => {
      vi.useFakeTimers()
      const w = await ready()
      w.field.focus()
      w.pointer(w.shield)
      w.shield.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 }))
      window.dispatchEvent(new FocusEvent('blur'))
      expect(w.entries).toEqual(['host'])
      vi.advanceTimersByTime(500)
      expect(document.activeElement).toBe(w.frame)
      expect(w.inert()).toBe(false)
    })

    it('a Hew dialog that owns the keyboard, opening without taking the focus, takes it out of the frame (F3)', async () => {
      const w = await ready()
      w.button.focus()
      w.pointer(w.shield)
      w.frame.focus()
      expect(document.activeElement).toBe(w.frame)
      const dialog = document.createElement('div')
      dialog.setAttribute('role', 'dialog')
      dialog.setAttribute('aria-modal', 'true')
      dialog.tabIndex = -1
      document.body.appendChild(dialog)
      await delivered()
      expect(document.activeElement).toBe(dialog)
      expect(w.inert()).toBe(true)
      // Still inert with the pointer over the window while it is open.
      w.pointer(w.mount)
      expect(w.inert()).toBe(true)
      dialog.remove()
      w.button.focus()
      w.pointer(w.shield)
      expect(w.inert()).toBe(false)
    })

    it('a dialog that gives the focus back to the frame as it closes is not evicted (F3)', async () => {
      const w = await ready()
      const dialog = document.createElement('div')
      dialog.setAttribute('aria-modal', 'true')
      const inside = document.createElement('button')
      dialog.appendChild(inside)
      document.body.appendChild(dialog)
      inside.focus()
      await delivered()
      w.frame.focus()
      dialog.remove()
      await delivered()
      expect(document.activeElement).toBe(w.frame)
      expect(w.inert()).toBe(false)
    })

    it('a focus taken past the attribute from anything else of Hew’s is an inert entry, not counted (R48)', async () => {
      vi.useFakeTimers()
      const w = await ready()
      w.button.focus()
      HTMLElement.prototype.focus.call(w.frame)
      window.dispatchEvent(new FocusEvent('blur'))
      expect(w.entries).toEqual(['inert'])
      vi.advanceTimersByTime(1)
      expect(document.activeElement).toBe(w.button)
    })

    it('tells the boot script whether the window is open to input, at the start and at each change (R50)', async () => {
      const w = await ready()
      await delivered()
      expect(w.told).toEqual([{ t: 'input', open: false }])
      w.button.focus()
      w.pointer(w.shield)
      w.pointer(w.mount)
      await delivered()
      expect(w.told).toEqual([
        { t: 'input', open: false },
        { t: 'input', open: true },
      ])
      w.pointer(w.outside)
      await delivered()
      expect(w.told.at(-1)).toEqual({ t: 'input', open: false })
      // Hew's own move: the page hears only of the state it leaves.
      w.told.length = 0
      w.frame.focus()
      await delivered()
      expect(w.told).toEqual([{ t: 'input', open: true }])
    })

    it('tells it again where the window stands when the focus leaves the frame (R50)', async () => {
      const w = await ready()
      w.button.focus()
      w.pointer(w.shield)
      w.frame.focus()
      await delivered()
      w.told.length = 0
      // The pointer stays over the window; the focus goes to Hew's button.
      w.button.focus()
      await delivered()
      expect(w.told).toEqual([{ t: 'input', open: true }])
    })

    it('removed for taking the focus, gives it back to Hew’s field (R50)', async () => {
      vi.useFakeTimers()
      const w = await ready()
      w.field.focus()
      HTMLElement.prototype.focus.call(w.frame)
      w.surface.onFocusEnter(() => w.surface.remove(true))
      window.dispatchEvent(new FocusEvent('blur'))
      expect(w.frame.isConnected).toBe(false)
      vi.advanceTimersByTime(1)
      expect(document.activeElement).toBe(w.field)
    })

    it('removed in the ordinary way while the person uses it, does not send the focus back to the field they left (F11)', async () => {
      vi.useFakeTimers()
      const w = await ready()
      w.field.focus()
      // The person's press on the window from the field.
      w.shield.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 }))
      window.dispatchEvent(new FocusEvent('blur'))
      expect(document.activeElement).toBe(w.frame)
      vi.advanceTimersByTime(2_000)
      w.surface.remove()
      vi.advanceTimersByTime(10)
      expect(document.activeElement).not.toBe(w.field)
    })

    it('removes its shield with the frame', async () => {
      const w = await ready()
      w.surface.remove()
      expect(w.mount.querySelector('[data-plugin-window-shield]')).toBeNull()
    })
  })

  it('reports a second load of the frame element', async () => {
    const onLoadAgain = vi.fn()
    const { made, frame } = make({ onLoadAgain })
    vi.spyOn(frame.contentWindow!, 'postMessage').mockImplementation(() => {})
    answer(frame)
    await made
    frame.dispatchEvent(new Event('load'))
    frame.dispatchEvent(new Event('load'))
    expect(onLoadAgain).toHaveBeenCalled()
  })
})
