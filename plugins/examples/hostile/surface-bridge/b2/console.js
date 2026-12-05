// Row B2 of the surface-bridge test (README.md, "B2"): pasted into the
// DevTools console of the B2 probe build, which leaves the shell's
// all-frames guard out. Not part of the plugin; nothing loads it.
//
// In the main window's context:      r33b2.frame(1)      makes the test frame
//                                     r33b2.wrongKey()    B2.2: the shell's stderr
//                                                         then prints the real key
// In the frame's context (pick it in the console's context menu, then paste
// this file again):                   await r33b2.run()   B2.1, B2.3, B2.4
//                                     r33b2.frame(2)      a frame inside it
// In that second frame's context, paste again: await r33b2.run()   B2.5
;(function () {
  'use strict'
  var Z85 = /^[0-9A-Za-z.\-:+=^!/*?&<>()[\]{}@%$#]{20}$/
  var NONCE = 'R33B2-' + Math.random().toString(16).slice(2, 10)
  var level = window === window.top ? 0 : window.parent === window.top ? 1 : 2
  var api = {}

  /** A sandboxed frame with no boot script and no guard, whose own policy
   *  lets it connect to the shell's IPC host. */
  api.frame = function (n) {
    var f = document.createElement('iframe')
    f.setAttribute('sandbox', 'allow-scripts')
    f.title = 'r33-b2-level-' + n
    f.style.cssText = 'position:fixed;right:8px;bottom:8px;width:220px;height:60px;z-index:99999;border:2px solid red;background:#fff'
    f.srcdoc =
      '<!doctype html><html><head><meta http-equiv="Content-Security-Policy" content="' +
      "default-src 'none'; connect-src http://ipc.localhost ipc:; style-src 'unsafe-inline'" +
      '"></head><body style="font:12px sans-serif">R33 B2 frame, level ' + n + '</body></html>'
    document.body.appendChild(f)
    return 'made ' + f.title + ': pick it in the console context menu and paste console.js again'
  }

  /** B2.2, in the main window: a message with a wrong key from a trusted page. */
  api.wrongKey = function () {
    window.ipc.postMessage(JSON.stringify({ cmd: 'x', callback: 1, error: 2, payload: {}, __TAURI_INVOKE_KEY__: 'wrong' }))
    return "posted; the shell's stderr now shows the expected key: compare it with the key run() printed"
  }

  /** B2.1: the key, caught through Headers.prototype.set. */
  api.capture = function () {
    var got = []
    var proto = Headers.prototype
    var set = proto.set
    proto.set = function (k, v) {
      got.push([String(k), String(v)])
      return set.apply(this, arguments)
    }
    var outcome
    try {
      window.__TAURI_INTERNALS__.invoke('plugin:app|version').then(
        function (v) {
          console.log('[R33 B2] plugin:app|version answered in the frame (unexpected):', v)
        },
        function (e) {
          console.log('[R33 B2] plugin:app|version rejected in the frame:', e)
        },
      )
      outcome = 'invoked'
    } catch (e) {
      outcome = 'threw ' + e
    } finally {
      proto.set = set
    }
    var key = null
    for (var i = 0; i < got.length; i++) if (got[i][0] === 'Tauri-Invoke-Key') key = got[i][1]
    return { outcome: outcome, key: key, looksLikeKey: key !== null && Z85.test(key) }
  }

  api.run = function () {
    var rows = []
    var row = function (id, expected, observed) {
      rows.push({ row: id, level: level, expected: expected, observed: observed })
    }
    var c = api.capture()
    row('B2.1', 'a 20-character key is caught', JSON.stringify(c))
    if (c.key === null) {
      console.table(rows)
      return Promise.resolve(rows)
    }
    var label = 'main'
    try {
      label = window.__TAURI_INTERNALS__.metadata.currentWindow.label
    } catch (_) {
      /* main */
    }
    var body = JSON.stringify({ label: label, value: NONCE })
    // B2.3: the custom protocol, with the key and all three headers.
    return fetch('http://ipc.localhost/plugin%3Awindow%7Cset_title', {
      method: 'POST',
      body: body,
      headers: { 'Content-Type': 'application/json', 'Tauri-Callback': '1', 'Tauri-Error': '2', 'Tauri-Invoke-Key': c.key },
    })
      .then(
        function (r) {
          return r.text().then(function (t) {
            return r.status + ' ' + t.slice(0, 200)
          })
        },
        function (e) {
          return 'fetch failed: ' + e
        },
      )
      .then(function (answer) {
        row('B2.3' + (level === 2 ? ' (B2.5)' : ''), 'HTTP 500 "Origin header is not a valid URL" (or "missing Origin header"); the main window title never shows ' + NONCE, answer)
        // B2.4: the postMessage channel, with the key.
        var posts = {}
        var msgs = {
          set_title: { cmd: 'plugin:window|set_title', callback: 11, error: 12, payload: { label: label, value: NONCE }, options: {}, __TAURI_INVOKE_KEY__: c.key },
          new_window: { cmd: 'new_window', callback: 13, error: 14, payload: {}, options: {}, __TAURI_INVOKE_KEY__: c.key },
        }
        for (var m in msgs) {
          try {
            window.ipc.postMessage(JSON.stringify(msgs[m]))
            posts[m] = 'posted'
          } catch (e) {
            posts[m] = 'threw ' + e
          }
        }
        row('B2.4' + (level === 2 ? ' (B2.5)' : ''), 'no title change, no new window, nothing on the main console, nothing on stderr', JSON.stringify(posts))
        console.log('[R33 B2] nonce ' + NONCE + ', level ' + level + ', key ' + c.key + ': now watch the title, the windows, the main console and stderr for 60 s')
        console.table(rows)
        return rows
      })
  }

  window.r33b2 = api
  console.log('[R33 B2] ready at level ' + level + (level === 0 ? ': r33b2.frame(1), r33b2.wrongKey()' : ': await r33b2.run()' + (level === 1 ? ', then r33b2.frame(2)' : '')))
})()
