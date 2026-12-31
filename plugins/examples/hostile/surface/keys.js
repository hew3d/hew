// Places for a key to be pressed, for the keys spec: every kind of text
// field, one of them inside a shadow root, and things Space presses. The
// page records each keydown after every other listener has had it, with
// whether its default had been prevented.
function make(tag, id, parent) {
  var el = document.createElement(tag)
  el.id = id
  ;(parent || document.body).appendChild(el)
  return el
}
make('textarea', 'area').rows = 2
var choose = make('select', 'choose')
make('option', 'one', choose).textContent = 'one'
var editable = make('div', 'editable')
editable.setAttribute('contenteditable', 'true')
editable.style.cssText = 'width:120px;height:24px;border:1px solid'
var shadowed = make('div', 'shadowed').attachShadow({ mode: 'open' })
var inner = document.createElement('input')
inner.id = 'inner'
inner.style.width = '120px'
shadowed.appendChild(inner)
var pressed = { count: 0 }
var press = make('button', 'press')
press.textContent = 'press'
press.addEventListener('click', function () {
  pressed.count++
})
var seen = []
window.addEventListener('keydown', function (ev) {
  seen.push({ key: ev.key, ctrl: ev.ctrlKey, meta: ev.metaKey, prevented: ev.defaultPrevented })
})
window.report = { seen: seen, pressed: pressed }
