// setHTMLUnsafe.
globalThis.hewRoute = function (url, rel) {
  const d = document.createElement('div')
  document.body.appendChild(d)
  d.setHTMLUnsafe('<link rel="' + rel + '" href="' + url + '">')
}
