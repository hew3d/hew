window.flood = function () {
  for (var i = 0; i < 1000; i++) {
    setTimeout(
      function (n) {
        throw new Error('surface error flood ' + n)
      },
      0,
      i,
    )
  }
  return true
}
window.report = { loaded: true }
