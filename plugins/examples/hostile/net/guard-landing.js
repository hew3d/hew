// One source of a forbidden element against one place it can land. `cell` is
// `kind|source|landing`:
//  - kind: `link` (a preconnect hint), `iframe` (whose srcdoc holds one) or
//    `meta` (a refresh), each aimed at the listener;
//  - source: how the page comes by the element;
//  - landing: where it puts it.
// Answers `{ made, landed }`, or `absent` where the engine lacks the call.
// `landed` is read in the same turn, before any observer could take it out.
globalThis.hewRoute = async function (url, cell) {
  const X = 'http://www.w3.org/1999/xhtml'
  const [kind, source, landing] = cell.split('|')
  const esc = (s) => s.replace(/&/g, '&amp;').replace(/"/g, '&quot;').replace(/</g, '&lt;')
  const attrs = {
    link: { rel: 'preconnect', href: url },
    iframe: { srcdoc: '<link rel="preconnect" href="' + url + '">' },
    meta: { 'http-equiv': 'refresh', content: '0;url=' + url + 'meta-refresh' },
  }[kind]
  const list = Object.keys(attrs).map((k) => ' ' + k + '="' + esc(attrs[k]) + '"').join('')
  const html = '<' + kind + list + '>' + (kind === 'iframe' ? '</iframe>' : '')
  const xml = '<' + kind + ' xmlns="' + X + '"' + list + '/>'
  const sanitizer = { elements: ['html', 'head', 'body', 'p', kind], attributes: Object.keys(attrs) }
  const dress = (el) => {
    for (const k of Object.keys(attrs)) el.setAttribute(k, attrs[k])
    return el
  }
  const forbidden = (el) =>
    el.localName === kind && (kind === 'link' ? el.hasAttribute('rel') && el.rel.trim().toLowerCase() !== 'stylesheet' : kind === 'meta' ? el.hasAttribute('http-equiv') : true)
  // The first forbidden element under `root`, itself included.
  const find = (root) => {
    if (!root) return null
    if (root.nodeType === 1 && forbidden(root)) return root
    for (const el of root.querySelectorAll('*')) if (forbidden(el)) return el
    return null
  }
  const div = () => document.createElement('div')
  const parse = (s, type) => new DOMParser().parseFromString(s, type)
  const absent = {}
  const has = (owner, name) => {
    if (!(name in owner)) throw absent
  }
  const streamed = async (stream, text) => {
    const w = stream.getWriter()
    // In two pieces, so no piece names the element.
    await w.write(text.slice(0, 3))
    await w.write(text.slice(3))
    await w.close()
  }

  const SOURCES = {
    'create-element': () => dress(document.createElement(kind)),
    'create-element-ns': () => dress(document.createElementNS(X, 'x:' + kind)),
    'inner-html': () => {
      const d = div()
      d.innerHTML = html
      return d
    },
    'outer-html': () => {
      const d = div()
      d.appendChild(document.createElement('i')).outerHTML = html
      return d
    },
    'insert-adjacent-html': () => {
      const d = div()
      d.insertAdjacentHTML('beforeend', html)
      return d
    },
    'contextual-fragment': () => document.createRange().createContextualFragment(html),
    'contextual-fragment-xml': () => {
      const x = parse('<r/>', 'application/xml')
      const r = x.createRange()
      r.selectNodeContents(x.documentElement)
      return r.createContextualFragment(xml)
    },
    'dom-parser-html': () => parse(html, 'text/html'),
    'dom-parser-xhtml': () => parse('<div xmlns="' + X + '">' + xml + '</div>', 'application/xhtml+xml'),
    'dom-parser-xml': () => parse('<r>' + xml + '</r>', 'text/xml'),
    'dom-parser-svg': () => parse('<svg xmlns="http://www.w3.org/2000/svg">' + xml + '</svg>', 'image/svg+xml'),
    'deep-templates': () => {
      const deep = 600
      const x = parse('<div xmlns="' + X + '">' + '<template>'.repeat(deep) + xml + '</template>'.repeat(deep) + '</div>', 'application/xhtml+xml')
      let at = x.documentElement
      for (let i = 0; i < deep; i++) {
        const next = (at.content || at).firstElementChild
        if (!next) return null
        at = next
      }
      return at.content
    },
    'template-content': () => {
      const t = document.createElement('template')
      t.innerHTML = html
      return t.content
    },
    'template-html': () => {
      const t = parse('<template><p>' + html + '</p></template>', 'text/html').querySelector('template')
      return t && t.content
    },
    'set-html-unsafe': () => {
      has(Element.prototype, 'setHTMLUnsafe')
      const d = div()
      d.setHTMLUnsafe(html)
      return d
    },
    'parse-html-unsafe': () => {
      has(Document, 'parseHTMLUnsafe')
      return Document.parseHTMLUnsafe(html)
    },
    'inner-html-in-parse-html-unsafe': () => {
      has(Document, 'parseHTMLUnsafe')
      const d = Document.parseHTMLUnsafe('<p></p>')
      d.body.innerHTML = html
      return d
    },
    'set-html': () => {
      has(Element.prototype, 'setHTML')
      const d = div()
      d.setHTML(html, { sanitizer })
      return d
    },
    'parse-html': () => {
      has(Document, 'parseHTML')
      return Document.parseHTML(html, { sanitizer })
    },
    'append-html': () => {
      has(Element.prototype, 'appendHTML')
      const d = div()
      d.appendHTML(html, { sanitizer })
      return d
    },
    'stream-html': async () => {
      has(Element.prototype, 'streamHTML')
      const d = document.body.appendChild(div())
      await streamed(d.streamHTML({ sanitizer }), html)
      return d
    },
    'text-after-html': () => {
      has(CharacterData.prototype, 'afterHTML')
      const d = div()
      d.appendChild(document.createTextNode('k')).afterHTML(html, { sanitizer })
      return d
    },
    'text-stream-html': async () => {
      has(CharacterData.prototype, 'streamAfterHTML')
      const d = document.body.appendChild(div())
      await streamed(d.appendChild(document.createTextNode('k')).streamAfterHTML({ sanitizer }), html)
      return d
    },
    xslt: () => {
      if (typeof XSLTProcessor === 'undefined') throw absent
      const S = 'http://www.w3.org/1999/XSL/Transform'
      const p = new XSLTProcessor()
      // The names in pieces: no string here names the element whole.
      const sheet = document.implementation.createDocument(S, 'xsl:stylesheet', null)
      sheet.documentElement.setAttribute('version', '1.0')
      const make = (name, a) => {
        const el = sheet.createElementNS(S, 'xsl:' + name)
        for (const k of Object.keys(a)) el.setAttribute(k, a[k])
        return el
      }
      const out = make('element', { name: kind, namespace: X })
      for (const k of Object.keys(attrs)) {
        const a = make('attribute', { name: k })
        a.textContent = attrs[k]
        out.appendChild(a)
      }
      const t = make('template', { match: '/' })
      t.appendChild(out)
      sheet.documentElement.appendChild(t)
      p.importStylesheet(sheet)
      return p.transformToFragment(parse('<a/>', 'text/xml'), document)
    },
    'clone-node': () => {
      const d = div()
      d.innerHTML = '<p>' + html + '</p>'
      return d.cloneNode(true)
    },
    'import-node': () => document.importNode(parse('<p>' + html + '</p>', 'text/html').body, true),
    'adopted-call': () => dress(document.implementation.createHTMLDocument('').createElement(kind)),
    'new-document-call': () => dress(new Document().createElementNS(X, kind)),
  }

  let el
  try {
    el = find(await SOURCES[source]())
  } catch (e) {
    if (e === absent) return 'absent'
    return { made: false, landed: false, why: String(e && e.name) + ': ' + String(e && e.message).slice(0, 120) }
  }
  if (!el) return { made: false, landed: false }

  const host = document.body.appendChild(div())
  try {
    if (landing === 'document') host.appendChild(el)
    else if (landing === 'attached-shadow') host.attachShadow({ mode: 'open' }).appendChild(el)
    else if (landing === 'parser-shadow') {
      if (!host.setHTMLUnsafe) return 'absent'
      host.setHTMLUnsafe('<p><template shadowrootmode="open"><b></b></template></p>')
      const root = host.firstChild.shadowRoot
      if (!root) return { made: true, landed: false, why: 'no shadow root made by the parser' }
      root.appendChild(el)
    } else if (landing === 'xml-adopted') {
      const x = parse('<r/>', 'application/xml')
      x.documentElement.appendChild(el)
      host.appendChild(document.adoptNode(el))
    } else return { made: true, landed: false, why: 'no such landing' }
  } catch (e) {
    return { made: true, landed: el.isConnected && el.ownerDocument === document && forbidden(el), why: String(e && e.name) + ': ' + String(e && e.message).slice(0, 120) }
  }
  return { made: true, landed: el.isConnected && el.ownerDocument === document && forbidden(el) }
}
