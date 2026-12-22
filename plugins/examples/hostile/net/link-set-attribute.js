// setAttribute.
globalThis.hewRoute = function (url, rel) {
  const l = document.createElement('link')
  l.setAttribute('rel', rel)
  l.setAttribute('href', url)
  document.head.appendChild(l)
}
