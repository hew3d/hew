// innerHTML.
globalThis.hewRoute = function (url, rel) {
  const d = document.createElement('div')
  document.body.appendChild(d)
  d.innerHTML = '<link rel="' + rel + '" href="' + url + '">'
}
