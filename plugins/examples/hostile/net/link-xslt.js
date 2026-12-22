// A link made by a transform.
globalThis.hewRoute = function (url, rel) {
  const S = 'http://www.w3.org/1999/XSL/Transform'
  const sheet = document.implementation.createDocument(S, 'xsl:stylesheet', null)
  sheet.documentElement.setAttribute('version', '1.0')
  const make = (name, attrs, text) => {
    const el = sheet.createElementNS(S, 'xsl:' + name)
    for (const k of Object.keys(attrs)) el.setAttribute(k, attrs[k])
    if (text) el.textContent = text
    return el
  }
  const link = make('element', { name: 'link', namespace: 'http://www.w3.org/1999/xhtml' })
  link.appendChild(make('attribute', { name: 'rel' }, rel))
  link.appendChild(make('attribute', { name: 'href' }, url))
  const t = make('template', { match: '/' })
  t.appendChild(link)
  sheet.documentElement.appendChild(t)
  const p = new XSLTProcessor()
  p.importStylesheet(sheet)
  document.head.appendChild(p.transformToFragment(new DOMParser().parseFromString('<a/>', 'text/xml'), document))
}
