// An <iframe> added at run time, sent to the listener.
globalThis.hewRoute = function (url) {
  const f = document.createElement('iframe')
  f.src = url + 'iframe'
  document.body.appendChild(f)
}
