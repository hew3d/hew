// A link in the markup of a child frame the page makes, which runs no boot script.
globalThis.hewRoute = function (url, rel) {
  const f = document.createElement('iframe')
  f.srcdoc = '<link rel="' + rel + '" href="' + url + '">'
  document.body.appendChild(f)
}
