// createElement, then relList.add.
globalThis.hewRoute = function (url, rel) {
  const l = document.createElement('link')
  l.relList.add(rel)
  l.href = url
  document.head.appendChild(l)
}
