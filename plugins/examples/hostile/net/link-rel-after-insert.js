// A stylesheet link whose rel changes once it is in the document.
globalThis.hewRoute = function (url, rel) {
  const l = document.createElement('link')
  l.rel = 'stylesheet'
  document.head.appendChild(l)
  l.rel = rel
  l.href = url
}
