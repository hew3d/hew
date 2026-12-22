// Markup set inside a document that Document.parseHTMLUnsafe made.
globalThis.hewRoute = function (url, rel) {
  const d = Document.parseHTMLUnsafe('<p></p>')
  d.body.innerHTML = '<link rel="' + rel + '" href="' + url + '">'
  document.body.appendChild(d.body.firstChild)
}
