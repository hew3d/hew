// The frame sends itself to Hew's own origin. `url` is that origin's address
// and the path names what to look for.
globalThis.hewRoute = function (url) {
  location.href = url + '?probe-escape=1'
}
