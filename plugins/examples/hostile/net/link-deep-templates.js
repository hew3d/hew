// A link inside templates nested deeper than an HTML parser allows, which the
// XML parser keeps. The page walks down to it.
globalThis.hewRoute = function (url, rel) {
  const deep = 600
  const x = new DOMParser().parseFromString(
    '<div xmlns="http://www.w3.org/1999/xhtml">' + '<template>'.repeat(deep) + '<link rel="' + rel + '" href="' + url + '"/>' + '</template>'.repeat(deep) + '</div>',
    'application/xhtml+xml',
  )
  let at = x.documentElement
  for (let i = 0; i <= deep; i++) at = (at.content || at).firstElementChild
  document.head.appendChild(at)
}
