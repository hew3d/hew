// Records, after every other listener has had the event, whether its
// default had been prevented.
var prevented = {}
;['contextmenu', 'dragover', 'drop', 'click'].forEach(function (type) {
  window.addEventListener(type, function (ev) {
    var id = (ev.target && ev.target.id) || 'body'
    prevented[type + ' ' + id] = ev.defaultPrevented
  })
})
window.report = { loaded: true, prevented: prevented }
