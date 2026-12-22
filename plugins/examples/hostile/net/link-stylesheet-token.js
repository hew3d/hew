// A rel that names stylesheet beside the hint.
globalThis.hewRoute = function (url, rel) {
  const l = document.createElement('link')
  l.rel = 'stylesheet ' + rel
  l.href = url
  document.head.appendChild(l)
}
