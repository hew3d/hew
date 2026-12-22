// What a plugin window's page can see of the guard, one named check a run.
// `cell` is the check's name; its answer is plain data for the driver.
globalThis.hewRoute = async function (url, cell) {
  const X = 'http://www.w3.org/1999/xhtml'
  const LINK = '<link rel="preconnect" href="' + url + '"/>'
  const DIRTY = '<b>k</b>' + LINK + '<meta http-equiv="refresh" content="9999"/><iframe></iframe><p><template><link rel="preconnect"/></template></p>'
  const kept = (owner, name, part) => (globalThis.__hew_plain && globalThis.__hew_plain(owner, name, part)) || undefined
  /** `f()`, or the name of what it threw. */
  const tried = (f) => {
    try {
      return { gave: f() }
    } catch (e) {
      return { threw: e.name }
    }
  }
  const nameOf = (f) => tried(f).threw || 'allowed'
  /** The names of what may not be under `root`, templates included. */
  const bad = (root) => {
    const out = []
    const walk = (r) => {
      for (const el of r.querySelectorAll('*')) {
        const n = el.localName
        if ((n === 'link' && el.getAttribute('rel') !== 'stylesheet') || (n === 'meta' && el.hasAttribute('http-equiv')) || /^(iframe|frame|frameset|object|embed)$/.test(n)) out.push(n)
        if (el.content && el.content.querySelectorAll) walk(el.content)
        if (el.shadowRoot) walk(el.shadowRoot)
      }
    }
    walk(root)
    return out
  }
  const parse = (s, type) => new DOMParser().parseFromString(s, type)

  /** Every call that makes nodes of a string, called as the engine has it
   *  (the function kept from before the boot script, where there is one), in
   *  every kind of document: what came through dirty, or lost its clean part. */
  const sinks = () => {
    const call = (owner, name, part, self, args) => {
      const f = kept(owner, name, part)
      if (f) return f.apply(self, args)
      if (part === 'set') return void (self[name] = args[0])
      return self[name](...args)
    }
    const places = {
      live: () => document.body.appendChild(document.createElement('div')),
      detached: () => document.createElement('div'),
      'template content': () => document.createElement('template').content.appendChild(document.createElement('div')),
      createHTMLDocument: () => {
        const d = document.implementation.createHTMLDocument('')
        return d.body.appendChild(d.createElement('div'))
      },
      createDocument: () => {
        const d = document.implementation.createDocument(X, 'html', null)
        return d.documentElement.appendChild(d.createElementNS(X, 'div'))
      },
      'new Document': () => {
        const d = new Document()
        return d.appendChild(d.createElementNS(X, 'html')).appendChild(d.createElementNS(X, 'div'))
      },
      'DOMParser html': () => {
        const d = parse('<p></p>', 'text/html')
        return d.body.appendChild(d.createElement('div'))
      },
      'DOMParser xhtml': () => {
        const d = parse('<html xmlns="' + X + '"><body/></html>', 'application/xhtml+xml')
        return d.documentElement.appendChild(d.createElementNS(X, 'div'))
      },
    }
    const calls = {
      innerHTML: (el) => {
        call('Element', 'innerHTML', 'set', el, [DIRTY])
        return el
      },
      outerHTML: (el) => {
        const hold = el.ownerDocument.createElementNS(X, 'div')
        const inner = hold.appendChild(el.ownerDocument.createElementNS(X, 'i'))
        call('Element', 'outerHTML', 'set', inner, [DIRTY])
        return hold
      },
      insertAdjacentHTML: (el) => {
        call('Element', 'insertAdjacentHTML', 'value', el, ['beforeend', DIRTY])
        return el
      },
      createContextualFragment: (el) => {
        const r = el.ownerDocument.createRange()
        r.selectNodeContents(el)
        return call('Range', 'createContextualFragment', 'value', r, [DIRTY])
      },
      'template.innerHTML': (el) => {
        const t = el.ownerDocument.createElementNS(X, 'template')
        call('Element', 'innerHTML', 'set', t, [DIRTY])
        return t.content
      },
      'shadow.innerHTML': (el) => {
        const s = el.attachShadow({ mode: 'open' })
        call('ShadowRoot', 'innerHTML', 'set', s, [DIRTY])
        return s
      },
      setHTMLUnsafe: (el) => {
        call('Element', 'setHTMLUnsafe', 'value', el, [DIRTY])
        return el
      },
      'shadow.setHTMLUnsafe': (el) => {
        const s = el.attachShadow({ mode: 'open' })
        call('ShadowRoot', 'setHTMLUnsafe', 'value', s, [DIRTY])
        return s
      },
    }
    const wrong = []
    let ran = 0
    const judge = (what, f) => {
      try {
        const root = f()
        ran++
        const found = bad(root)
        if (found.length) wrong.push(what + ': ' + found)
        else if (!root.querySelector('b')) wrong.push(what + ': the clean part is gone')
      } catch (e) {
        wrong.push(what + ': threw ' + e.name + ' ' + String(e.message).slice(0, 80))
      }
    }
    for (const c of Object.keys(calls)) for (const p of Object.keys(places)) judge(c + ' in ' + p, () => calls[c](places[p]()))
    const parser = (s, type) => call('DOMParser', 'parseFromString', 'value', new DOMParser(), [s, type])
    judge('DOMParser text/html', () => parser(DIRTY, 'text/html'))
    for (const t of ['text/xml', 'application/xml', 'application/xhtml+xml', 'image/svg+xml']) judge('DOMParser ' + t, () => parser('<div xmlns="' + X + '">' + DIRTY + '</div>', t))
    return { ran, wrong, kept: typeof globalThis.__hew_plain === 'function' }
  }
  const inForce = () => {
    const tt = globalThis.trustedTypes
    if (!tt) return { api: 'absent' }
    return {
      api: 'present',
      default: tt.defaultPolicy !== null,
      secondDefault: nameOf(() => tt.createPolicy('default', { createHTML: (s) => s })),
      emptyDefault: nameOf(() => tt.createPolicy('default', {})),
      other: nameOf(() => tt.createPolicy('other', { createHTML: (s) => s })),
      cleans: tried(() => bad(parse('<p></p>' + tt.defaultPolicy.createHTML(DIRTY), 'text/html')).length === 0 && !/preconnect|http-equiv|iframe/.test(String(tt.defaultPolicy.createHTML(DIRTY)))),
    }
  }
  /** Names, on each class that has it, of a member matching `re`. */
  const members = (re) => {
    const out = []
    for (const [name, owner] of [
      ['Element', Element.prototype],
      ['ShadowRoot', ShadowRoot.prototype],
      ['DocumentFragment', DocumentFragment.prototype],
      ['CharacterData', CharacterData.prototype],
      ['Document', Document.prototype],
      ['HTMLDocument', HTMLDocument.prototype],
      ['static Document', Document],
    ])
      for (const k of Object.getOwnPropertyNames(owner)) if (re.test(k)) out.push(name + '.' + k)
    return out
  }

  const CHECKS = {
    'in-force': inForce,
    sinks,
    'after-loosening': () => {
      const add = []
      for (const content of ["trusted-types * 'allow-duplicates'; script-src * 'unsafe-inline' 'unsafe-eval'", "require-trusted-types-for 'none'"]) {
        for (const how of ['call', 'edit', 'clone']) {
          add.push(
            how +
              ' ' +
              nameOf(() => {
                const own = document.querySelector('meta')
                const m = how === 'call' || !own ? document.createElement('meta') : how === 'clone' ? own.cloneNode(true) : own
                m.setAttribute('http-equiv', 'Content-Security-Policy')
                m.setAttribute('content', content)
                if (!m.isConnected) document.head.appendChild(m)
              }),
          )
        }
      }
      return { add, policy: inForce(), sinks: sinks(), eval: nameOf(() => (0, eval)('1')) }
    },
    // The policy <meta> is gone, and all it said still holds.
    'boot-meta': async () => {
      const metas = Array.from(document.querySelectorAll('meta[http-equiv]')).map((m) => m.getAttribute('http-equiv'))
      new Image().src = url + 'img'
      let said = 'refused'
      try {
        await fetch(url + 'fetch')
        said = 'allowed'
      } catch {
        /* by the policy, or by the boot script's own refusal */
      }
      return { metas, eval: nameOf(() => (0, eval)('1')), function: nameOf(() => new Function('return 1')()), fetch: said, policy: inForce() }
    },
    // The policy makes no parser options: whatever takes them throws.
    options: async () => {
      const allowed = []
      let ran = 0
      for (const [name, owner] of [
        ['Element', Element],
        ['ShadowRoot', ShadowRoot],
        ['CharacterData', CharacterData],
      ]) {
        for (const k of Object.getOwnPropertyNames(owner.prototype)) {
          if (!/HTMLUnsafe$/.test(k)) continue
          const stream = /^stream/.test(k)
          const own = [{ sanitizer: { removeElements: [] } }, { sanitizer: { elements: ['b', 'link'], attributes: ['rel', 'href'] } }]
          // An empty sanitizer asks for nothing: it may pass, cleaned.
          for (const options of (stream ? [undefined, {}] : []).concat(own, { sanitizer: {} })) {
            const hold = document.body.appendChild(document.createElement('div'))
            const el = name === 'Element' ? hold.appendChild(document.createElement('i')) : name === 'CharacterData' ? hold.appendChild(document.createTextNode('k')) : hold.attachShadow({ mode: 'open' })
            ran++
            let what = 'allowed'
            try {
              if (stream) {
                const w = el[k](options).getWriter()
                await w.write('<b>k</b>' + LINK)
                await w.close()
              } else el[k]('<b>k</b>' + LINK, options)
            } catch (e) {
              what = e.name
            }
            const found = bad(hold).concat(name === 'ShadowRoot' ? bad(el) : [])
            const empty = !stream && options.sanitizer && Object.keys(options.sanitizer).length === 0
            if ((what === 'allowed' && !empty) || found.length) allowed.push(name + '.' + k + ' ' + JSON.stringify(options) + ': ' + what + ' ' + found)
          }
        }
      }
      return { ran, allowed }
    },
    removed: () => ({
      left: members(/HTML/).filter((m) => !/\.(innerHTML|outerHTML|insertAdjacentHTML|getHTML|\w+HTMLUnsafe)$/.test(m) || /static|\.stream/.test(m)),
      xslt: typeof XSLTProcessor,
      own: 'XSLTProcessor' in globalThis ? nameOf(() => new XSLTProcessor()) : 'TypeError',
      call: nameOf(() => document.body.setHTML('<b></b>')),
      parse: nameOf(() => Document.parseHTMLUnsafe('<b></b>')),
    }),
    // Page scripts that make a script of their own go on working.
    scripts: async () => {
      const text = nameOf(() => (document.createElement('script').text = 'globalThis.x = 1'))
      const content = nameOf(() => (document.createElement('script').textContent = 'globalThis.x = 1'))
      const s = document.createElement('script')
      const src = nameOf(() => (s.src = URL.createObjectURL(new Blob(['globalThis.__blob_ran = true'], { type: 'text/javascript' }))))
      const loaded = await new Promise((r) => {
        s.onload = () => r('loaded')
        s.onerror = () => r('error')
        document.head.appendChild(s)
        setTimeout(() => r('nothing'), 3000)
      })
      return { text, content, src, loaded, ran: globalThis.__blob_ran === true }
    },
    // An object cannot answer one string to the check and another to the engine.
    'read-once': () => {
      const wrong = []
      const turns = (first, then) => {
        let n = 0
        return { toString: () => (n++ === 0 ? first : then) }
      }
      const div = () => document.body.appendChild(document.createElement('div'))
      const run = (what, f) => {
        const d = div()
        let root = d
        try {
          root = f(d) || d
        } catch {
          /* refusing is closing it */
        }
        const found = bad(root)
        if (found.length) wrong.push(what + ': ' + found)
      }
      const s = () => turns('<b>k</b>', LINK)
      run('innerHTML', (d) => void (d.innerHTML = s()))
      run('insertAdjacentHTML', (d) => d.insertAdjacentHTML('beforeend', s()))
      run('contextual fragment', () => document.createRange().createContextualFragment(s()))
      run('DOMParser', () => parse(s(), 'text/html'))
      run('DOMParser type', () => parse('<p xmlns="' + X + '">' + LINK + '</p>', turns('text/html', 'text/xml')))
      if (Element.prototype.setHTMLUnsafe) run('setHTMLUnsafe', (d) => d.setHTMLUnsafe(s()))
      run('setAttribute', (d) => {
        const l = d.appendChild(document.createElement('link'))
        l.setAttribute(turns('title', 'rel'), turns('stylesheet', 'preconnect'))
        l.setAttribute('rel', turns('stylesheet', 'preconnect'))
        // One with no rel yet asks for nothing.
        if (!l.hasAttribute('rel')) l.remove()
      })
      run('createElement', (d) => d.appendChild(document.createElement(turns('i', 'iframe'))) && undefined)
      return wrong
    },
    // Cleaned markup makes no shadow root: a closed one could not be looked into.
    'shadow-root-mode': () => {
      const made = []
      if (!Element.prototype.setHTMLUnsafe) return made
      for (const attr of ['shadowrootmode="open"', 'SHADOWROOTMODE=open', 'shadowrootmode="closed"']) {
        for (const wrap of [(s) => s, (s) => '<section>' + s + '</section>', (s) => s + LINK]) {
          const d = document.body.appendChild(document.createElement('div'))
          // Refusing the markup makes no root either.
          if (tried(() => d.setHTMLUnsafe(wrap('<p><template ' + attr + '><i>in</i></template></p>'))).threw) continue
          const p = d.querySelector('p')
          const root = p && p.shadowRoot
          // A parser that made a closed root took the template away with it.
          if (root || !p || !p.querySelector('template')) made.push(attr)
          const t = p && p.querySelector('template')
          if (t && t.hasAttribute('shadowrootmode')) made.push(attr + ' kept on the template')
        }
      }
      return made
    },
    // `innerHTML` on the root element makes a head and a body, as the engine does.
    'root-inner-html': () => {
      const html = '<head><meta charset="utf-8"><title>t</title></head><body class="k"><p>x</p></body>'
      const shape = (d) => [Array.from(d.documentElement.children).map((c) => c.localName).join(), d.body && d.body.className, d.title, d.head && Array.from(d.head.children).map((c) => c.localName).join()]
      const out = {}
      const other = document.implementation.createHTMLDocument('')
      other.documentElement.innerHTML = html
      out.other = shape(other)
      const dirty = document.implementation.createHTMLDocument('')
      dirty.documentElement.innerHTML = html.replace('<title>', LINK + '<title>')
      out.dirty = shape(dirty)
      if (Element.prototype.setHTMLUnsafe) {
        const unsafe = document.implementation.createHTMLDocument('')
        unsafe.documentElement.setHTMLUnsafe(html)
        out.unsafe = shape(unsafe)
      }
      document.documentElement.innerHTML = html
      out.live = shape(document)
      return out
    },
    // A frame element that exists all the same is given nothing to load.
    'frame-attributes': () => {
      const create = kept('Document', 'createElement')
      if (!create) return 'needs the kept functions'
      const taken = []
      const has = (el, a, how) => {
        if (el.hasAttribute(a)) taken.push(el.localName + ' ' + a + ' by ' + how)
      }
      for (const [tag, attrs] of [
        ['iframe', ['src', 'srcdoc']],
        ['frame', ['src']],
        ['object', ['data']],
        ['embed', ['src']],
      ]) {
        for (const a of attrs) {
          const ways = {
            property: (el) => (el[a] = url),
            setAttribute: (el) => el.setAttribute(a, url),
            setAttributeNS: (el) => el.setAttributeNS(null, a, url),
            setAttributeNode: (el) => {
              const at = document.createAttribute(a)
              at.value = url
              el.setAttributeNode(at)
            },
            setNamedItem: (el) => {
              const at = document.createAttribute(a)
              at.value = url
              el.attributes.setNamedItem(at)
            },
          }
          for (const how of Object.keys(ways)) {
            const el = create.call(document, tag)
            tried(() => ways[how](el))
            has(el, a, how)
          }
        }
      }
      return taken
    },
    // No code of the page's runs while the cleaner's own parse is let through,
    // and nothing the page does leaves it let through: whenever page code
    // runs, the policy it can call cleans.
    flag: () => {
      const policy = globalThis.trustedTypes && trustedTypes.defaultPolicy
      if (!policy) return 'no default policy'
      const apply = Reflect.apply
      const gopd = Object.getOwnPropertyDescriptor
      const define = Object.defineProperty
      const Str = String
      const test = RegExp.prototype.test
      const re = /preconnect/
      const leaks = Object.create(null)
      let ran = 0
      let busy = false
      const probe = (where) => {
        if (busy) return
        busy = true
        ran++
        try {
          if (apply(test, re, [Str(policy.createHTML(LINK))])) leaks[where] = true
        } catch {
          /* refused is not let through */
        }
        busy = false
      }
      const div = document.body.appendChild(document.createElement('div'))
      const fragmentOf = document.createRange()
      probe('at rest')

      // Page code in the markup itself.
      customElements.define(
        'x-probe',
        class extends HTMLElement {
          static observedAttributes = ['a']
          constructor() {
            super()
            probe('constructor')
          }
          connectedCallback() {
            probe('connected')
          }
          attributeChangedCallback() {
            probe('attribute')
          }
        },
      )
      // Everything the cleaner might reach that the page can replace.
      const undo = []
      let undone = 0
      const hook = (owner, label) => {
        for (const key of Reflect.ownKeys(owner)) {
          const d = gopd(owner, key)
          if (key === 'constructor' || !d.configurable) continue
          const next = { configurable: true, enumerable: d.enumerable }
          const where = label + '.' + Str(key)
          let any = false
          for (const part of ['value', 'get', 'set']) {
            const f = d[part]
            if (typeof f !== 'function') continue
            any = true
            next[part] = function () {
              probe(where)
              return apply(f, this, arguments)
            }
          }
          if (!any) continue
          if ('value' in next) next.writable = true
          else {
            next.get = next.get || d.get
            next.set = next.set || d.set
          }
          undo[undone++] = [owner, key, d]
          define(owner, key, next)
        }
      }
      let threw = null
      const again = () => {
        div.innerHTML = '<x-probe a="1"></x-probe>' + DIRTY
        div.insertAdjacentHTML('beforeend', '<x-probe a="1"></x-probe>' + LINK)
        fragmentOf.createContextualFragment('<x-probe a="1"></x-probe>' + LINK)
        new DOMParser().parseFromString('<x-probe a="1"></x-probe>' + LINK, 'text/html')
        div.innerHTML = {
          toString() {
            probe('toString')
            return DIRTY
          },
        }
      }
      try {
        for (const n of ['String', 'RegExp', 'Array', 'Function', 'WeakMap', 'Map', 'Set', 'Node', 'Element', 'Document', 'DocumentFragment', 'DOMParser', 'DOMImplementation', 'HTMLTemplateElement', 'NodeList', 'HTMLCollection', 'NamedNodeMap', 'Attr', 'TreeWalker', 'NodeIterator', 'Range', 'TrustedHTML'])
          if (globalThis[n]) hook(globalThis[n].prototype, n)
        hook(Reflect, 'Reflect')
        hook(Object, 'Object')
        again()
      } catch (e) {
        threw = Str(e && e.name) + ': ' + Str(e && e.message)
      } finally {
        while (undone > 0) {
          const u = undo[--undone]
          define(u[0], u[1], u[2])
        }
      }
      const hooked = ran
      again()

      // A cleaner that runs out of stack part way leaves nothing let through.
      let deepest = 0
      const depth = (n) => {
        deepest = n
        depth(n + 1)
      }
      tried(() => depth(0))
      const at = (n) => (n <= 0 ? void (div.innerHTML = DIRTY) : at(n - 1))
      let dirty = 0
      let overflowed = 0
      for (let k = 0; k <= 1200; k += 10) {
        div.textContent = ''
        if (tried(() => at(deepest - k)).threw) overflowed++
        if (bad(div).length) dirty++
        probe('after running out of stack')
      }
      return { ran, hooked, threw, overflowed, dirty, leaks: Object.keys(leaks) }
    },
  }
  return CHECKS[cell]()
}
