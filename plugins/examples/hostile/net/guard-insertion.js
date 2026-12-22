// One call that puts a node into the window's document, given a forbidden
// element that already exists. The guard keeps a page from coming by one, so
// the element is made with functions the driver kept from before the boot
// script (`__hew_plain`): this is what the calls do once that first line has
// failed. `cell` is `kind|form|call`; `clean` and `stylesheet` are the kinds
// that must still go in. Answers `{ landed, kept }`, `kept`
// being whether those functions were there.
globalThis.hewRoute = function (url, cell) {
  const [kind, form, name] = cell.split('|')
  const kept = (owner, member) => (globalThis.__hew_plain && globalThis.__hew_plain(owner, member)) || globalThis[owner].prototype[member]
  const createElement = kept('Document', 'createElement')
  const setAttribute = kept('Element', 'setAttribute')
  const appendChild = kept('Node', 'appendChild')
  const inert = document.implementation.createHTMLDocument('')
  const make = (n) => createElement.call(inert, n)
  const put = (to, n) => appendChild.call(to, n)
  const set = (el, k, v) => setAttribute.call(el, k, v)
  const bad = make({ clean: 'i', stylesheet: 'link' }[kind] || kind)
  if (kind === 'link') {
    set(bad, 'rel', 'preconnect')
    set(bad, 'href', url)
  } else if (kind === 'stylesheet') {
    set(bad, 'rel', 'stylesheet')
    set(bad, 'href', URL.createObjectURL(new Blob([''], { type: 'text/css' })))
  } else if (kind === 'meta') {
    set(bad, 'http-equiv', 'refresh')
    set(bad, 'content', '9999')
  }
  /** The bad element inside a `tag` of the inert document. */
  const inside = (tag) => {
    const el = make(tag)
    put(el, bad)
    return el
  }
  let node = bad
  if (form === 'nested') {
    node = make('div')
    put(node, inside('p'))
  } else if (form === 'fragment') {
    node = inert.createDocumentFragment()
    put(node, inside('p'))
  }

  const host = document.body.appendChild(document.createElement('div'))
  const at = host.appendChild(document.createElement('b'))
  const words = host.appendChild(document.createTextNode('k'))
  const shadow = () => document.body.appendChild(document.createElement('div')).attachShadow({ mode: 'open' })
  const range = () => {
    const r = document.createRange()
    r.selectNodeContents(at)
    return r
  }
  const table = () => document.body.appendChild(document.createElement('table'))
  const select = () => {
    const s = document.body.appendChild(document.createElement('select'))
    s.appendChild(document.createElement('option'))
    return s
  }
  /** The document with no element in it, nor a doctype unless it is `kept`. */
  const emptied = (kept) => {
    document.documentElement.remove()
    if (!kept && document.doctype) document.doctype.remove()
    return document
  }
  const CALLS = {
    'Node.appendChild': () => host.appendChild(node),
    'Node.insertBefore': () => host.insertBefore(node, at),
    'Node.replaceChild': () => host.replaceChild(node, at),
    'Element.append': () => host.append('a', node),
    'Element.prepend': () => host.prepend(node, 'a'),
    'Element.replaceChildren': () => host.replaceChildren('a', node),
    'Element.before': () => at.before('a', node),
    'Element.after': () => at.after('a', node),
    'Element.replaceWith': () => at.replaceWith('a', node),
    'Element.insertAdjacentElement': () => at.insertAdjacentElement('afterend', node),
    'CharacterData.before': () => words.before(node),
    'CharacterData.after': () => words.after(node),
    'CharacterData.replaceWith': () => words.replaceWith(node),
    'ShadowRoot.appendChild': () => shadow().appendChild(node),
    'ShadowRoot.append': () => shadow().append(node),
    'ShadowRoot.prepend': () => shadow().prepend(node),
    'ShadowRoot.replaceChildren': () => shadow().replaceChildren(node),
    'Range.insertNode': () => range().insertNode(node),
    'Range.surroundContents': () => range().surroundContents(node),
    // Setters and calls that insert the subtree they are given.
    'Document.append': () => emptied().append(inside('html')),
    'Document.prepend': () => emptied().prepend(inside('html')),
    'Document.replaceChildren': () => emptied().replaceChildren(inside('html')),
    'DocumentType.after': () => {
      const type = document.doctype || document.insertBefore(document.implementation.createDocumentType('html', '', ''), document.documentElement)
      emptied(true)
      type.after(inside('html'))
    },
    'Document.body': () => (document.body = inside('body')),
    'HTMLTableElement.caption': () => (table().caption = inside('caption')),
    'HTMLTableElement.tHead': () => (table().tHead = inside('thead')),
    'HTMLTableElement.tFoot': () => (table().tFoot = inside('tfoot')),
    'HTMLSelectElement.add': () => select().add(inside('option')),
    'HTMLSelectElement[0]': () => (select()[0] = inside('option')),
    'HTMLOptionsCollection.add': () => select().options.add(inside('option')),
    'HTMLOptionsCollection[0]': () => (select().options[0] = inside('option')),
  }
  let why
  try {
    CALLS[name]()
  } catch (e) {
    why = String(e && e.name) + ': ' + String(e && e.message).slice(0, 120)
  }
  return { landed: bad.isConnected && bad.ownerDocument === document, kept: typeof globalThis.__hew_plain === 'function', why }
}
