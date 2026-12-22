// A link parsed by DOMParser, moved into the document.
globalThis.hewRoute = function (url, rel) {
  const p = new DOMParser().parseFromString('<link rel="' + rel + '" href="' + url + '">', 'text/html')
  document.head.appendChild(p.querySelector('link'))
}
