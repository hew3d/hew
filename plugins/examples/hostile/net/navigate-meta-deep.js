// A refresh <meta> out of templates nested deeper than an HTML parser allows.
globalThis.hewRoute = function (url) {
  const deep = 600
  const x = new DOMParser().parseFromString(
    '<div xmlns="http://www.w3.org/1999/xhtml">' + '<template>'.repeat(deep) + '<meta http-equiv="refresh" content="0;url=' + url + 'meta-refresh"/>' + '</template>'.repeat(deep) + '</div>',
    'application/xhtml+xml',
  )
  let m = x.documentElement
  for (let i = 0; i <= deep; i++) m = (m.content || m).firstElementChild
  document.head.appendChild(m)
}
