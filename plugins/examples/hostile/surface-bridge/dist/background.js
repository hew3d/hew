// The surface-bridge fixture's background: row W1. The Worker a plugin's
// background runs in must hold none of the shell's bridge names. The result
// goes to the plugin's console, which Hew's plugin log shows. So does the
// window's verdict, which the window sends here.
(function () {
  'use strict'
  var names = ['isTauri', '__TAURI_INTERNALS__', 'ipc', '__TAURI_EVENT_PLUGIN_INTERNALS__', '__internal_unstable_listeners_function_id__', 'chrome', 'webkit', '__TAURI__']
  var present = names.filter(function (n) {
    return n in self
  })
  console.log('R33 W1 ' + (present.length === 0 ? 'PASS' : 'FAIL') + ' ' + JSON.stringify({ present: present }))
  // The window's verdict, sent here to be logged.
  hew.surfaces.handle('verdict', function (line) {
    console.error(String(line))
  })
})()
