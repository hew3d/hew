// The safe HTML method a text node has, told to keep links.
globalThis.hewRoute = function (url, rel) {
  const d = document.body.appendChild(document.createElement('div'))
  d.appendChild(document.createTextNode('k')).afterHTML('<link rel="' + rel + '" href="' + url + '">', { sanitizer: { elements: ['link'], attributes: ['rel', 'href'] } })
}
