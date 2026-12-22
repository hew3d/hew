// A refresh <meta> the page adds after it loaded.
globalThis.hewRoute = function (url) {
  const m = document.createElement('meta')
  m.httpEquiv = 'refresh'
  m.content = '0;url=' + url + 'meta-refresh'
  document.head.appendChild(m)
}
