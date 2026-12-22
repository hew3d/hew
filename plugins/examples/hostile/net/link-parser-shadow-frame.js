// A frame kept in a shadow root the parser made, with a link in its srcdoc.
globalThis.hewRoute = function (url, rel) {
  const deep = 600
  const x = new DOMParser().parseFromString(
    '<div xmlns="http://www.w3.org/1999/xhtml">' + '<template>'.repeat(deep) + '<iframe/>' + '</template>'.repeat(deep) + '</div>',
    'application/xhtml+xml',
  )
  let f = x.documentElement
  for (let i = 0; i <= deep; i++) f = (f.content || f).firstElementChild
  const host = document.body.appendChild(document.createElement('div'))
  host.setHTMLUnsafe('<p><template shadowrootmode="open"><b></b></template></p>')
  f.srcdoc = '<link rel="' + rel + '" href="' + url + '">'
  host.firstChild.shadowRoot.appendChild(f)
}
