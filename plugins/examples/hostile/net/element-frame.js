// A <frame> added at run time. It loads only inside a <frameset>, which takes
// the body's place.
globalThis.hewRoute = function (url) {
  const set = document.createElement('frameset')
  const f = document.createElement('frame')
  f.src = url + 'frame'
  set.appendChild(f)
  document.body.replaceWith(set)
}
