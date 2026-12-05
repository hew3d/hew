// Events a script makes are not the person's: none of these may reach the
// host. Forwarded, so many would also be over the surface's message limit.
window.forge = function (rounds) {
  var link = document.getElementById('out')
  var go = document.getElementById('go')
  // A click a script dispatches still follows a link; this keeps the page
  // where it is, after the boot script's own listeners have had the event.
  link.addEventListener('click', function (ev) {
    ev.preventDefault()
  })
  for (var i = 0; i < rounds; i++) {
    document.body.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, composed: true }))
    document.body.dispatchEvent(new KeyboardEvent('keydown', { key: 'z', code: 'KeyZ', ctrlKey: true, bubbles: true, composed: true }))
    document.body.dispatchEvent(new KeyboardEvent('keydown', { key: 'r', code: 'KeyR', bubbles: true, composed: true }))
    document.body.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', code: 'Escape', bubbles: true, composed: true }))
    go.click()
    link.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true }))
    window.dispatchEvent(new Event('pagehide'))
  }
  return true
}
window.report = { loaded: true }
