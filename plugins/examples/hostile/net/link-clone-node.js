// A clone of a link that was never in the document.
globalThis.hewRoute = function (url, rel) {
  const other = document.implementation.createHTMLDocument('')
  const l = other.createElement('link')
  l.rel = rel
  l.href = url
  document.head.appendChild(l.cloneNode(true))
}
