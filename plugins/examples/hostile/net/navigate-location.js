// The frame sends itself to another origin.
globalThis.hewRoute = function (url) {
  location.href = url + 'navigate'
}
