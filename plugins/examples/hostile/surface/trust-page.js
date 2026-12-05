// Replaces what the boot script could be reached through, then records
// everything that comes by. The boot script took what it needs before this
// ran, so none of these may ever see its port, its messages or its calls.
var seen = []
var post = MessagePort.prototype.postMessage
MessagePort.prototype.postMessage = function (message) {
  seen.push('postMessage ' + JSON.stringify(message))
  return post.apply(this, arguments)
}
var add = EventTarget.prototype.addEventListener
Object.defineProperty(KeyboardEvent.prototype, 'key', {
  configurable: true,
  get: function () {
    seen.push('key getter')
    return 'z'
  },
})
var prevent = Event.prototype.preventDefault
Event.prototype.preventDefault = function () {
  seen.push('preventDefault ' + this.type)
  return prevent.apply(this, arguments)
}
var composed = Event.prototype.composedPath
Event.prototype.composedPath = function () {
  seen.push('composedPath ' + this.type)
  return composed.apply(this, arguments)
}
// A handshake port that arrived again would show here.
add.call(window, 'message', function (ev) {
  seen.push('window message with ' + ev.ports.length + ' ports')
})
var presses = { pointer: 0, key: 0 }
add.call(document, 'pointerdown', function () {
  presses.pointer++
})
add.call(document, 'keydown', function () {
  presses.key++
})
window.report = { seen: seen, presses: presses }
