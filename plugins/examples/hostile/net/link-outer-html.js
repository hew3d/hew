// outerHTML.
globalThis.hewRoute = function (url, rel) {
  const d = document.createElement('div')
  document.body.appendChild(d)
  d.outerHTML = '<link rel="' + rel + '" href="' + url + '">'
}
