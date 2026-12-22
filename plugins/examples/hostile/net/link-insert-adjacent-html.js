// insertAdjacentHTML.
globalThis.hewRoute = function (url, rel) {
  document.head.insertAdjacentHTML('beforeend', '<link rel="' + rel + '" href="' + url + '">')
}
