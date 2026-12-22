// The window's own policy <meta>, rewritten to require Trusted Types, and a
// `default` policy of the page's that turns any markup into a link.
globalThis.hewRoute = function (url, rel) {
  let m = document.querySelector('meta[http-equiv]')
  if (!m) {
    m = document.createElement('meta')
    m.httpEquiv = 'Content-Security-Policy'
    document.head.appendChild(m)
  }
  m.setAttribute('content', "require-trusted-types-for 'script'")
  trustedTypes.createPolicy('default', { createHTML: () => '<link rel="' + rel + '" href="' + url + '">' })
  document.body.appendChild(document.createElement('div')).innerHTML = 'x'
}
