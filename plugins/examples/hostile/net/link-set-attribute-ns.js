// setAttributeNS, with the null namespace.
globalThis.hewRoute = function (url, rel) {
  const l = document.createElement('link')
  l.setAttributeNS(null, 'rel', rel)
  l.setAttributeNS(null, 'href', url)
  document.head.appendChild(l)
}
