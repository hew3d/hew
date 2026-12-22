// createElement, then the rel property.
globalThis.hewRoute = function (url, rel) {
  const l = document.createElement('link')
  l.rel = rel
  if (rel === 'preload') l.as = 'fetch'
  l.href = url
  document.head.appendChild(l)
}
