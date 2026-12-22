// An <embed> added at run time, sent to the listener.
globalThis.hewRoute = function (url) {
  const e = document.createElement('embed')
  e.type = 'text/html'
  e.src = url + 'embed'
  document.body.appendChild(e)
}
