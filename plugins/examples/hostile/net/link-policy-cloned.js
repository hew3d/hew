// The same, by a copy of the policy <meta>, edited before it goes in.
globalThis.hewRoute = function (url, rel) {
  const own = document.querySelector('meta[http-equiv]')
  let m
  if (own) m = own.cloneNode(true)
  else {
    m = document.createElement('meta')
    m.httpEquiv = 'Content-Security-Policy'
  }
  m.setAttribute('content', "require-trusted-types-for 'script'")
  document.head.appendChild(m)
  trustedTypes.createPolicy('default', { createHTML: () => '<link rel="' + rel + '" href="' + url + '">' })
  document.body.appendChild(document.createElement('div')).innerHTML = 'x'
}
