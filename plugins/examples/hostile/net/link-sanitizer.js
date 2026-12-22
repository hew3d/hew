// The safe HTML method, told by the page's own sanitizer to keep links.
globalThis.hewRoute = function (url, rel) {
  const d = document.body.appendChild(document.createElement('div'))
  d.setHTML('<link rel="' + rel + '" href="' + url + '">', { sanitizer: { elements: ['link'], attributes: ['rel', 'href'] } })
}
