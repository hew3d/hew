// An <iframe> out of templates nested deeper than an HTML parser allows.
globalThis.hewRoute = function (url) {
  const deep = 600
  const x = new DOMParser().parseFromString(
    '<div xmlns="http://www.w3.org/1999/xhtml">' + '<template>'.repeat(deep) + '<iframe src="' + url + 'iframe"/>' + '</template>'.repeat(deep) + '</div>',
    'application/xhtml+xml',
  )
  let f = x.documentElement
  for (let i = 0; i <= deep; i++) f = (f.content || f).firstElementChild
  document.body.appendChild(f)
}
