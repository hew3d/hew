// Range.createContextualFragment.
globalThis.hewRoute = function (url, rel) {
  const range = document.createRange()
  range.selectNode(document.body)
  document.head.appendChild(range.createContextualFragment('<link rel="' + rel + '" href="' + url + '">'))
}
