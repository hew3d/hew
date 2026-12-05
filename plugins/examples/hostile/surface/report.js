// What the page found, for the spec to read from inside the frame.
window.order.push('report')
var gone = ['meta[http-equiv="refresh"]', 'base', 'link[rel]', 'iframe', 'object', 'embed', 'meta[name="hew-nonce"]']
document.getElementById('attr').addEventListener('click', function () {
  window.listenerRan = true
})
window.report = {
  order: window.order.slice(),
  seesA: typeof fromA === 'string' ? fromA : null,
  readyState: document.readyState,
  lang: document.documentElement.lang,
  dir: document.documentElement.dir,
  left: gone.filter(function (s) {
    return document.querySelector(s) !== null
  }),
}
