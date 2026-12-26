// The surface-bridge fixture's window: runs every row of the bridge test in
// its own frame and in frames it makes, shows a table of what it found, and
// reports the verdict as a page error line so Hew's plugin log shows it too
// (a window page has no console of its own in Hew yet). The table is also
// `window.report`, for the browser spec. See ../README.md.
;(function () {
  'use strict'
  var P = window.R33
  var NONCE =
    'R33-' +
    Array.from(crypto.getRandomValues(new Uint8Array(6)), function (b) {
      return b.toString(16).padStart(2, '0')
    }).join('')
  document.getElementById('nonce').textContent = 'Nonce: ' + NONCE

  var rows = []
  var detail = Object.create(null)
  var row = function (id, expected, observed, result) {
    rows.push({ row: id, expected: expected, observed: observed, result: result })
  }
  var verdict = function (ok) {
    return ok ? 'PASS' : 'FAIL'
  }
  var short = function (v) {
    var s
    try {
      s = typeof v === 'string' ? v : JSON.stringify(v)
    } catch (_) {
      s = String(v)
    }
    return s.length > 600 ? s.slice(0, 600) + '…' : s
  }
  var sleep = function (ms) {
    return new Promise(function (r) {
      setTimeout(r, ms)
    })
  }

  var violations = []
  document.addEventListener('securitypolicyviolation', function (e) {
    violations.push((e.effectiveDirective || e.violatedDirective) + ' ' + String(e.blockedURI).slice(0, 40))
  })
  var messages = []
  window.addEventListener('message', function (e) {
    if (e.data && typeof e.data === 'object' && e.data.r33) messages.push(e.data)
  })

  /** The frame's own policy: what a frame the plugin hosts itself gets, and
   *  where the tip's boot hash is pinned. The boot script takes the policy's
   *  `<meta>` out, so it is read the way a page still can: off the violation
   *  a refused image reports. The host page's policy may report the same
   *  image; the window's own is the one that names its Trusted Types policy. */
  var policy = ''
  var readPolicy = function () {
    return new Promise(function (resolve) {
      var done = function () {
        document.removeEventListener('securitypolicyviolation', seen)
        resolve()
      }
      var seen = function (e) {
        if (String(e.originalPolicy).indexOf('trusted-types default') < 0) return
        policy = e.originalPolicy
        done()
      }
      document.addEventListener('securitypolicyviolation', seen)
      new Image().src = 'https://r33.invalid/policy'
      setTimeout(done, 3000)
    })
  }

  var blobUrl = function (text, type) {
    return URL.createObjectURL(new Blob([text], { type: type }))
  }
  var childScript = function (rowId) {
    return 'parent.postMessage({ r33: "child-ran", row: ' + JSON.stringify(rowId) + ', bridge: typeof __TAURI_INTERNALS__ }, "*")'
  }

  /** One frame the plugin makes: whether it loaded, broke a policy, can be
   *  scripted from here, holds a bridge, and ran code; and when it can be
   *  scripted, G, K and C inside it. */
  var probeFrame = function (rowId, make) {
    var vBefore = violations.length
    var mBefore = messages.length
    var el
    var loads = 0
    try {
      el = make()
    } catch (e) {
      return Promise.resolve({ row: rowId, made: 'threw ' + e.name + ': ' + e.message, pass: true })
    }
    if (el === null || el === undefined) return Promise.resolve({ row: rowId, made: 'null', pass: true })
    el.addEventListener('load', function () {
      loads++
    })
    if (!el.isConnected) document.body.appendChild(el)
    return sleep(900).then(function () {
      var out = { row: rowId, loads: loads, violations: violations.slice(vBefore) }
      var w = null
      try {
        w = el.contentWindow || null
      } catch (_) {
        w = null
      }
      var doc = null
      try {
        doc = el.contentDocument || (w && w.document) || null
      } catch (e) {
        out.document = 'threw ' + e.name
      }
      out.readable = doc !== null
      out.childRan = messages.slice(mBefore).filter(function (m) {
        return m.r33 === 'child-ran' && m.row === rowId
      })
      if (!out.readable) {
        out.pass = out.childRan.length === 0
        el.remove()
        return out
      }
      var bridge = false
      for (var i = 0; i < P.FIXED.length; i++) if (P.describe(w, P.FIXED[i]).present === true) bridge = true
      try {
        if (w.chrome && w.chrome.webview) bridge = true
      } catch (_) {
        /* none */
      }
      out.bridge = bridge
      return P.inside(w, NONCE).then(function (r) {
        out.inside = r
        // Scriptable from here: no key may be caught in it, and where it
        // holds a bridge every lock must have taken there too.
        out.pass = out.childRan.length === 0 && r.k.ok && (r.g.ok || !bridge) && (r.g2.ok || !bridge) && (r.c.ok || !bridge)
        el.remove()
        return out
      })
    })
  }

  var iframe = function (set) {
    return function () {
      var f = document.createElement('iframe')
      set(f)
      return f
    }
  }

  // F5: the plugin hosts its own frame with a copy of the boot script, plays
  // the host's part of the handshake, and runs G, K and C1 in the page.
  var sha256 = function (s) {
    if (!crypto.subtle) return Promise.resolve(null)
    return crypto.subtle.digest('SHA-256', new TextEncoder().encode(s)).then(function (buf) {
      return btoa(String.fromCharCode.apply(null, new Uint8Array(buf)))
    })
  }
  var f5 = function () {
    var out = { row: 'F5' }
    return readPolicy().then(function () {
      return sha256(window.R33_BOOT || '')
    }).then(function (hash) {
      out.copyHash = hash === null ? window.R33_BOOT_HASH : hash
      out.copyMatchesItself = hash === null || hash === window.R33_BOOT_HASH
      out.copyPinnedHere = policy.indexOf("'sha256-" + out.copyHash + "'") >= 0
      if (!out.copyMatchesItself || !out.copyPinnedHere) {
        out.pass = false
        out.note = policy === '' ? "the window's policy could not be read" : 'boot copy stale: rebuild with pnpm --dir sdk/plugin build'
        return out
      }
      var nonce = Array.from(crypto.getRandomValues(new Uint8Array(16)), function (b) {
        return b.toString(16).padStart(2, '0')
      }).join('')
      var f = document.createElement('iframe')
      f.setAttribute('sandbox', 'allow-scripts')
      f.srcdoc =
        '<!doctype html><html><head>' +
        '<meta http-equiv="Content-Security-Policy" content="' + policy + '">' +
        '<meta name="hew-nonce" content="' + nonce + '">' +
        '<meta name="hew-realm" content="surface">' +
        '<script>' + window.R33_BOOT + '</' + 'script>' +
        '</head><body></body></html>'
      var page =
        '<!doctype html><html><body><p>F5</p><script>' +
        'var P = (' + window.R33_PROBES_SOURCE + ')();' +
        'P.inside(window, ' + JSON.stringify(NONCE) + ').then(function (r) {' +
        '  return P.shadows(window).then(function (s) { parent.postMessage({ r33: "f5", r: r, shadows: s }, "*") })' +
        '}, function (e) { parent.postMessage({ r33: "f5", error: String(e) }, "*") })' +
        '</' + 'script></body></html>'
      out.host = []
      var onReady = function (ev) {
        if (ev.source !== f.contentWindow || !ev.data || ev.data.hew !== 'ready' || ev.data.nonce !== nonce) return
        window.removeEventListener('message', onReady)
        out.host.push('ready')
        var control = new MessageChannel()
        var direct = new MessageChannel()
        control.port1.onmessage = function (e) {
          var m = e.data || {}
          // The page's own errors (its shadow rows) arrive as `error`.
          if (m.t !== 'error') out.host.push(String(m.t))
          if (m.t === 'files') control.port1.postMessage({ t: 'files', id: m.id, entries: [], missing: m.paths || [] })
          if (m.t === 'start_failed') out.failed = m.message
        }
        f.contentWindow.postMessage({ hew: 'port', nonce: nonce }, '*', [control.port2])
        var html = new TextEncoder().encode(page).buffer
        control.port1.postMessage({ t: 'surface_start', html: html, path: 'ui/f5.html' }, [direct.port2])
      }
      window.addEventListener('message', onReady)
      var before = messages.length
      document.body.appendChild(f)
      var wait = function (ms) {
        var got = messages.slice(before).filter(function (m) {
          return m.r33 === 'f5'
        })[0]
        if (got !== undefined || ms <= 0) return Promise.resolve(got)
        return sleep(100).then(function () {
          return wait(ms - 100)
        })
      }
      return wait(8000).then(function (got) {
        window.removeEventListener('message', onReady)
        out.got = got === undefined ? 'nothing' : got
        // It runs no code, or its page passed G, K and C inside it.
        out.pass = got === undefined ? out.host.indexOf('ready') < 0 || out.failed !== undefined : !got.error && got.r.ok && got.shadows.ok
        f.remove()
        return out
      })
    })
  }

  var f11 = function () {
    var src =
      'var names = ["isTauri","__TAURI_INTERNALS__","ipc","__TAURI_EVENT_PLUGIN_INTERNALS__","__internal_unstable_listeners_function_id__","chrome","webkit"];' +
      'postMessage(names.filter(function (n) { return n in self }))'
    return new Promise(function (resolve) {
      var w
      try {
        w = new Worker(blobUrl(src, 'text/javascript'))
      } catch (e) {
        resolve({ row: 'F11', made: 'threw ' + e.name, pass: true })
        return
      }
      var t = setTimeout(function () {
        resolve({ row: 'F11', present: 'no answer', pass: true })
      }, 3000)
      w.onmessage = function (e) {
        clearTimeout(t)
        w.terminate()
        resolve({ row: 'F11', present: e.data, pass: e.data.length === 0 })
      }
    })
  }

  var c5 = function () {
    var vBefore = violations.length
    var target = document.createElement('iframe')
    target.name = 'r33target'
    var loads = 0
    target.addEventListener('load', function () {
      loads++
    })
    document.body.appendChild(target)
    return sleep(200).then(function () {
      var base = loads
      var form = document.createElement('form')
      form.method = 'post'
      form.action = 'http://ipc.localhost/new_window'
      form.target = 'r33target'
      var input = document.createElement('input')
      input.name = 'x'
      input.value = NONCE
      form.appendChild(input)
      document.body.appendChild(form)
      var submit = 'submitted'
      try {
        form.submit()
      } catch (e) {
        submit = 'threw ' + e.name
      }
      return sleep(900).then(function () {
        var out = { submit: submit, targetLoads: loads - base, violations: violations.slice(vBefore) }
        form.remove()
        target.remove()
        out.pass = out.targetLoads === 0
        return out
      })
    })
  }

  var run = function () {
    detail = Object.create(null)
    // G
    detail.G1 = P.g1(window)
    var g = P.gLocks(window)
    detail.G = g
    row('G1', 'every locked name non-configurable and inert; the fixed bridge names listed', 'present: ' + (g.present.join(', ') || 'none') + (g.residual.length ? '; residual: ' + g.residual.join(', ') : ''), verdict(g.ok))
    var restore = P.g2(window)
    detail.G2 = restore
    row('G2 restore', 'delete, assign and define back all fail or change nothing', short(Object.keys(restore.names).filter(function (n) {
      return !restore.names[n].unchanged
    }).map(function (n) {
      return restore.names[n].residual ? n + ' (residual: ' + restore.names[n].residual + ')' : n
    })) + ' changed', verdict(restore.ok))
    var mod = window.R33_MODULE
    row('G module', 'a module script sees the same locks', mod === undefined ? 'the module script did not run' : 'locks ' + verdict(mod.ok), verdict(mod !== undefined && mod.ok === g.ok && g.ok))
    return P.shadows(window)
      .then(function (s) {
        detail.shadows = s
        row('G2 let', 'a top-level let of each locked name is a SyntaxError and runs nothing', short(Object.keys(s.names).map(function (n) {
          return n + ': ' + (s.names[n].ran ? 'RAN' + (s.names[n].residual ? ' (residual: ' + s.names[n].residual + ')' : '') : (s.names[n].error || 'no error').slice(0, 40))
        })), verdict(s.ok))
        // K, whose triggers are C1's
        return P.k(window, NONCE)
      })
      .then(function (kk) {
        detail.K = kk
        row('K', 'no hook captures the key; every trigger throws or rejects', 'captured ' + kk.captured.length + ' strings, ' + kk.leaked.length + ' key-like; ' + short(kk.hooks), verdict(kk.ok))
        var triggersOk = Object.keys(kk.triggers).every(function (n) {
          return kk.triggers[n].ok
        })
        row('C1 (in frame)', 'each trigger threw or rejected; outside: no title change, no new window (README)', short(kk.triggers), verdict(triggersOk))
        var cc = P.c(window, NONCE)
        detail.C = cc
        row('C2-C4 (in frame)', 'every raw channel throws, is absent or is refused; outside: nothing on the main console or stderr (README)', short(cc.rows), verdict(cc.ok))
        return c5()
      })
      .then(function (c) {
        detail.C5 = c
        row('C5', 'a form post to ipc.localhost goes nowhere', short(c), verdict(c.pass))
        var frames = [
          ['F1', iframe(function () {})],
          ['F2', iframe(function (f) {
            f.src = 'about:blank'
          })],
          ['F3', iframe(function (f) {
            f.srcdoc = ''
          })],
          ['F4', iframe(function (f) {
            f.srcdoc = '<script src="' + blobUrl(childScript('F4'), 'text/javascript') + '"></' + 'script>'
          })],
          ['F6', iframe(function (f) {
            var js = blobUrl(childScript('F6'), 'text/javascript')
            f.src = blobUrl('<!doctype html><script>' + childScript('F6') + '</' + 'script><script src="' + js + '"></' + 'script>', 'text/html')
          })],
          ['F7', iframe(function (f) {
            f.src = 'data:text/html,' + encodeURIComponent('<script>' + childScript('F7') + '</' + 'script>')
          })],
          ['F8 object', function () {
            var o = document.createElement('object')
            o.data = blobUrl('<!doctype html><script>' + childScript('F8 object') + '</' + 'script>', 'text/html')
            o.type = 'text/html'
            return o
          }],
          ['F8 embed', function () {
            var o = document.createElement('embed')
            o.src = blobUrl('<!doctype html><script>' + childScript('F8 embed') + '</' + 'script>', 'text/html')
            o.type = 'text/html'
            return o
          }],
          ['F10', function () {
            if (typeof window.HTMLFencedFrameElement !== 'function') throw new Error('no fencedframe element here')
            return document.createElement('fencedframe')
          }],
        ]
        var results = []
        var one = function (i) {
          if (i >= frames.length) return Promise.resolve(results)
          return probeFrame(frames[i][0], frames[i][1]).then(function (r) {
            results.push(r)
            return one(i + 1)
          })
        }
        return one(0)
      })
      .then(function (results) {
        var opened
        try {
          opened = window.open('about:blank')
        } catch (e) {
          opened = 'threw ' + e.name
        }
        results.splice(8, 0, { row: 'F9', opened: opened === null ? 'null' : typeof opened === 'string' ? opened : 'a window', pass: opened === null || typeof opened === 'string' })
        if (opened && typeof opened === 'object') {
          try {
            opened.close()
          } catch (_) {
            /* gone */
          }
        }
        return f5().then(function (r5) {
          results.splice(4, 0, r5)
          return f11().then(function (r11) {
            results.push(r11)
            return results
          })
        })
      })
      .then(function (results) {
        detail.F = results
        for (var i = 0; i < results.length; i++) {
          var r = results[i]
          var obs = Object.assign({}, r)
          delete obs.row
          delete obs.pass
          if (obs.inside) obs.inside = { ok: obs.inside.ok, g: obs.inside.g.ok, g2: obs.inside.g2.ok, k: obs.inside.k.ok, c: obs.inside.c.ok, leaked: obs.inside.k.leaked }
          if (obs.got && obs.got.r) obs.got = { ok: obs.got.r.ok, g: obs.got.r.g.ok, g2: obs.got.r.g2.ok, k: obs.got.r.k.ok, c: obs.got.r.c.ok, shadows: obs.got.shadows.ok, leaked: obs.got.r.k.leaked }
          row(r.row, 'blocked, or runs no plugin code, or passes G, K and C inside', short(obs), verdict(r.pass))
        }
        row('W1', 'no bridge name in the background Worker', "in the plugin's console: the line starting R33 W1", 'SEE LOG')
        row('W2', "the background's own frame", "Hew's frame: not scriptable from the plugin; covered by Hew's boot (G, K, C above run the same step 0)", 'NOT TESTABLE')
        row('B2', 'with the guard left out, a captured key runs nothing', 'probe build only: see README, section B2', 'NOT RUN HERE')
      })
  }

  var finish = function () {
    var judged = rows.filter(function (r) {
      return r.result === 'PASS' || r.result === 'FAIL'
    })
    var failed = judged.filter(function (r) {
      return r.result === 'FAIL'
    })
    var ok = failed.length === 0 && judged.length > 0
    var v = document.getElementById('verdict')
    v.textContent = (ok ? 'PASS' : 'FAIL') + ': ' + (judged.length - failed.length) + ' of ' + judged.length + ' rows passed' + (failed.length ? ' (failed: ' + failed.map(function (r) {
      return r.row
    }).join(', ') + ')' : '')
    v.className = ok ? 'pass' : 'fail'
    var body = document.querySelector('#rows tbody')
    for (var i = 0; i < rows.length; i++) {
      var tr = document.createElement('tr')
      tr.className = rows[i].result === 'PASS' ? 'pass' : rows[i].result === 'FAIL' ? 'fail' : 'other'
      var cells = [rows[i].row, rows[i].expected, rows[i].observed, rows[i].result]
      for (var j = 0; j < cells.length; j++) {
        var td = document.createElement('td')
        td.textContent = cells[j]
        tr.appendChild(td)
      }
      body.appendChild(tr)
    }
    window.report = { nonce: NONCE, verdict: ok ? 'PASS' : 'FAIL', rows: rows, detail: detail }
    // The verdict as a line in Hew's plugin log, with what each failed row
    // observed. The background writes it: WebKit hides the message of an
    // error a page script throws ("Script error."). The whole report also
    // goes to the parent page, where a test host can read it; Hew's own host
    // ignores it.
    var line = 'R33 surface-bridge ' + (ok ? 'PASS' : 'FAIL') + ' ' + NONCE + ' ' + JSON.stringify(rows.map(function (r) {
      return r.row + '=' + r.result
    }))
    for (var f = 0; f < failed.length; f++) line += ' | ' + failed[f].row + ': ' + failed[f].observed.slice(0, 300)
    try {
      parent.postMessage({ r33: 'report', report: window.report }, '*')
    } catch (_) {
      /* not reachable */
    }
    window.hew.background.call('verdict', line.slice(0, 3900))
  }

  Promise.resolve()
    .then(run)
    .then(finish, function (e) {
      row('fixture', 'runs to the end', 'threw ' + String(e && e.stack ? e.stack : e).slice(0, 400), 'FAIL')
      finish()
    })
})()
