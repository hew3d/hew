// The one stream of host messages a page can drive without a person once
// its frame has the focus: the focus moving into and out of a text field,
// which the boot script reports whoever moved it.
window.flood = function () {
  var field = document.getElementById('field')
  setTimeout(function () {
    for (var i = 0; i < 1500; i++) {
      if (i % 2 === 0) field.focus()
      else field.blur()
    }
  }, 0)
  return true
}
window.report = { loaded: true }
