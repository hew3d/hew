// An <object> added at run time, sent to the listener.
globalThis.hewRoute = function (url) {
  const o = document.createElement('object')
  o.type = 'text/html'
  o.data = url + 'object'
  document.body.appendChild(o)
}
