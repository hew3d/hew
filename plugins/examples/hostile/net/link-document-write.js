// document.write, which on a loaded document replaces it.
globalThis.hewRoute = function (url, rel) {
  document.write('<link rel="' + rel + '" href="' + url + '">')
  document.close()
}
