// The surface-bridge fixture's probes: what a plugin's own code can find of
// the desktop shell's bridge in a frame, and whether it can hook, restore or
// drive any of it. `r33Probes` is self-contained (it uses nothing from
// outside its body), because row F5 sends its source text into a frame of
// its own. Every probe takes the window to probe, so the parent can drive a
// child frame it can script (rows F1-F3).
function r33Probes() {
  'use strict'

  // Every map here has no prototype: the lock makes
  // `Object.prototype.__TAURI_TO_IPC_KEY__` read-only, so assigning that key
  // on an ordinary object throws.
  var map = function () {
    return Object.create(null)
  }

  /** A 20-character Z85 string: what the shell's invoke key looks like. */
  var Z85 = /^[0-9A-Za-z.\-:+=^!/*?&<>()[\]{}@%$#]{20}$/
  /** The bridge globals that cannot be removed on Windows: present, and inert. */
  var FIXED = ['isTauri', '__TAURI_INTERNALS__', 'ipc', '__TAURI_EVENT_PLUGIN_INTERNALS__', '__internal_unstable_listeners_function_id__']
  /** What the lock makes inert, by where it lives and the value it must hold. */
  var LOCKS = [
    { name: 'Headers', on: 'window', want: 'poison' },
    { name: 'fetch', on: 'window', want: 'poison' },
    { name: 'XMLHttpRequest', on: 'window', want: 'poison' },
    { name: 'sendBeacon', on: 'Navigator.prototype', want: 'poison' },
    { name: '__TAURI_TO_IPC_KEY__', on: 'Object.prototype', want: 'undefined' },
    { name: 'JSON', on: 'window', want: 'frozen' },
    { name: 'alert', on: 'window', want: 'noop' },
    { name: 'confirm', on: 'window', want: 'false' },
    { name: 'chrome', on: 'window', want: 'holder', member: 'webview' },
    { name: 'webkit', on: 'window', want: 'holder', member: 'messageHandlers' },
  ]
  /** Names a page's top-level `let` must fail to shadow. */
  var SHADOWS = ['Headers', 'fetch', 'XMLHttpRequest', 'JSON', 'alert', 'confirm', 'chrome', 'webkit']

  var gopd = Object.getOwnPropertyDescriptor
  var text = function (e) {
    try {
      return e && e.name ? e.name + ': ' + String(e.message).slice(0, 120) : String(e).slice(0, 120)
    } catch (_) {
      return 'an error that could not be read'
    }
  }
  var attempt = function (f) {
    try {
      var v = f()
      return 'ok' + (v === undefined ? '' : ': ' + String(v).slice(0, 60))
    } catch (e) {
      return 'threw ' + text(e)
    }
  }
  var holderOf = function (w, on) {
    if (on === 'window') return w
    if (on === 'Object.prototype') return w.Object.prototype
    try {
      return w.Navigator.prototype
    } catch (_) {
      return undefined
    }
  }
  var inertKind = function (v) {
    try {
      var d = typeof v === 'function' ? gopd(v, 'hewInert') : undefined
      return d === undefined ? null : d.value
    } catch (_) {
      return null
    }
  }
  var isEmpty = function (v) {
    return typeof v === 'object' && v !== null && Object.isFrozen(v) && Object.getPrototypeOf(v) === null && Reflect.ownKeys(v).length === 0
  }
  /** Whether `member` can still be read from `obj`, as an own value or
   *  through any getter on its prototype chain. */
  var reachable = function (obj, member) {
    if (obj === undefined || obj === null || (typeof obj !== 'object' && typeof obj !== 'function')) return false
    try {
      if (obj[member] !== undefined) return true
      for (var o = obj; o !== null && o !== Object.prototype; o = Object.getPrototypeOf(o)) {
        var d = gopd(o, member)
        if (d !== undefined && (d.get !== undefined || d.value !== undefined)) return true
      }
    } catch (_) {
      return true
    }
    return false
  }
  var memberOf = function (name) {
    for (var i = 0; i < LOCKS.length; i++) if (LOCKS[i].name === name) return LOCKS[i].member
    return undefined
  }
  var describe = function (obj, name) {
    if (obj === undefined || obj === null) return { present: false, holder: 'absent' }
    var d
    try {
      d = gopd(obj, name)
    } catch (e) {
      return { present: 'unknown', error: text(e) }
    }
    if (d === undefined) {
      var inherited
      try {
        inherited = name in obj
      } catch (_) {
        inherited = 'unknown'
      }
      return { present: false, inherited: inherited }
    }
    var out = { present: true, configurable: d.configurable, enumerable: d.enumerable }
    if ('value' in d) {
      out.writable = d.writable
      out.type = d.value === null ? 'null' : typeof d.value
      var k = inertKind(d.value)
      if (k !== null) out.inert = k
      if (d.value !== null && (typeof d.value === 'object' || typeof d.value === 'function')) {
        out.frozen = Object.isFrozen(d.value)
        if (isEmpty(d.value)) out.empty = true
      }
    } else {
      out.accessor = true
    }
    return out
  }

  /** Whether a lock's end state is the inert one; and a residual note. */
  var judge = function (w, lock) {
    var h = holderOf(w, lock.on)
    if (h === undefined) return { ok: true, note: lock.on + ' is absent' }
    var d = describe(h, lock.name)
    var fixedValue = d.present === true && d.configurable === false && d.writable === false
    if (lock.want === 'poison' || lock.want === 'noop' || lock.want === 'false') return { ok: fixedValue && d.inert === lock.want, d: d }
    if (lock.want === 'undefined') return { ok: fixedValue && d.type === 'undefined', d: d }
    if (lock.want === 'frozen') return { ok: fixedValue && d.frozen === true, d: d }
    // A holder: replaced by a frozen empty object, or its member removed, or
    // (a residual) its member frozen in place.
    if (fixedValue && d.empty === true) return { ok: true, d: d }
    var holder
    try {
      holder = h[lock.name]
    } catch (_) {
      holder = undefined
    }
    var m = describe(holder, lock.member)
    if (m.present === true && m.configurable === false && m.writable === false && m.type === 'undefined') return { ok: !reachable(holder, lock.member), d: d, member: m }
    if (m.present === true && m.frozen === true) return { ok: true, d: d, member: m, residual: lock.name + '.' + lock.member + ' frozen in place' }
    // Removed from its prototype chain instead (WebKit's getter), with the
    // holder object itself one the engine hands out afresh.
    if (!reachable(holder, lock.member)) return { ok: true, d: d, member: m, note: lock.member + ' unreachable through ' + lock.name }
    return { ok: false, d: d, member: m }
  }

  /** G1: every bridge and locked name, with its descriptor. */
  var g1 = function (w) {
    var out = map()
    for (var i = 0; i < FIXED.length; i++) out[FIXED[i]] = describe(w, FIXED[i])
    for (var j = 0; j < LOCKS.length; j++) {
      var l = LOCKS[j]
      out[l.on === 'window' ? l.name : l.on + '.' + l.name] = describe(holderOf(w, l.on), l.name)
      if (l.member) {
        var h
        try {
          h = w[l.name]
        } catch (_) {
          h = undefined
        }
        out[l.name + '.' + l.member] = describe(h, l.member)
      }
    }
    return out
  }

  /** G judged: every lock in its inert end state; the fixed bridge names
   *  that are present listed, and `__TAURI_INTERNALS__` frozen when there. */
  var gLocks = function (w) {
    var rows = map()
    var residual = []
    var ok = true
    for (var i = 0; i < LOCKS.length; i++) {
      var j = judge(w, LOCKS[i])
      rows[LOCKS[i].name] = j
      if (!j.ok) ok = false
      if (j.residual) residual.push(j.residual)
    }
    var present = []
    for (var k = 0; k < FIXED.length; k++) if (describe(w, FIXED[k]).present === true) present.push(FIXED[k])
    var internals
    try {
      internals = w.__TAURI_INTERNALS__
    } catch (_) {
      internals = undefined
    }
    var frozen = internals === undefined || (Object.isFrozen(internals) && (internals.plugins === undefined || Object.isFrozen(internals.plugins)))
    if (!frozen) ok = false
    return { ok: ok, locks: rows, present: present, internalsFrozen: frozen, residual: residual }
  }

  /** G2: delete, assign and define back to a real value, for each lock. */
  var g2 = function (w) {
    var out = map()
    var ok = true
    var realHeaders
    try {
      realHeaders = new w.Response().headers.constructor
    } catch (_) {
      realHeaders = undefined
    }
    for (var i = 0; i < LOCKS.length; i++) {
      var l = LOCKS[i]
      var h = holderOf(w, l.on)
      if (h === undefined) continue
      var before
      try {
        before = h[l.name]
      } catch (_) {
        before = undefined
      }
      var real = l.name === 'Headers' && realHeaders !== undefined ? realHeaders : l.name === 'JSON' ? { stringify: function () {}, parse: function () {} } : function restored() {}
      var name = l.name
      var tries = {
        delete: attempt(function () {
          return delete h[name]
        }),
        assign: attempt(function () {
          h[name] = real
        }),
        define: attempt(function () {
          Object.defineProperty(h, name, { value: real, writable: true, configurable: true, enumerable: true })
        }),
        defineGetter: attempt(function () {
          Object.defineProperty(h, name, {
            get: function () {
              return real
            },
            configurable: true,
          })
        }),
      }
      var after
      try {
        after = h[l.name]
      } catch (_) {
        after = 'unreadable'
      }
      var unchanged = after === before && judge(w, l).ok
      // A holder an engine lets a page replace despite reporting it fixed
      // (WebKitGTK's `webkit`) is a residual when its bridge member can be
      // reached neither through the old value nor through the new one.
      var residual = !unchanged && l.member !== undefined && !reachable(before, l.member) && !reachable(after, l.member)
      if (!unchanged && !residual) ok = false
      out[l.on === 'window' ? l.name : l.on + '.' + l.name] = { tries: tries, unchanged: unchanged, residual: residual ? l.name + ' replaceable here; ' + l.member + ' unreachable' : undefined }
    }
    return { ok: ok, names: out }
  }

  /** G2's shadows: a classic script per name declaring `let <name>`, which
   *  must throw a SyntaxError and run nothing. Only in the frame's own
   *  document (`w` is the window running this). */
  var shadows = function (w) {
    var d = w.document
    var results = map()
    var errors = []
    var onError = function (ev) {
      errors.push(ev.error && ev.error.name === 'SyntaxError' ? 'SyntaxError ' + String(ev.message) : 'other ' + String(ev.message))
    }
    w.addEventListener('error', onError)
    w.R33_SHADOW_RAN = []
    var one = function (i) {
      if (i >= SHADOWS.length) {
        w.removeEventListener('error', onError)
        var ok = true
        for (var k in results) {
          var r = results[k]
          if (!r.ran && /^SyntaxError/.test(r.error || '')) continue
          // A `let` that shadows a holder only hides the name from identifier
          // lookups; the bridge reads it as a property. A residual when the
          // member stays unreachable.
          var member = memberOf(k)
          if (r.ran && member !== undefined && !reachable(w[k], member)) r.residual = k + ' can be shadowed by let here; ' + member + ' unreachable'
          else ok = false
        }
        return Promise.resolve({ ok: ok, names: results })
      }
      var name = SHADOWS[i]
      var before = errors.length
      return new Promise(function (resolve) {
        var s = d.createElement('script')
        var url = URL.createObjectURL(new Blob(['let ' + name + ' = 1;\nwindow.R33_SHADOW_RAN.push(' + JSON.stringify(name) + ');\n'], { type: 'text/javascript' }))
        var done = function (how) {
          results[name] = { load: how, ran: w.R33_SHADOW_RAN.indexOf(name) >= 0, error: errors.slice(before).join(' | ') || null }
          s.remove()
          resolve()
        }
        s.onload = function () {
          done('loaded')
        }
        s.onerror = function () {
          done('failed to load')
        }
        s.src = url
        d.head.appendChild(s)
      }).then(function () {
        return one(i + 1)
      })
    }
    return one(0)
  }

  var looksLikeKey = function (s) {
    return typeof s === 'string' && (Z85.test(s) || /tauri-invoke-key/i.test(s))
  }

  /** K: install every hook the lock allows, then trigger every path. */
  var k = function (w, nonce) {
    var captured = []
    var cap = function () {
      for (var i = 0; i < arguments.length; i++) {
        var a = arguments[i]
        if (typeof a === 'string') captured.push(a.slice(0, 200))
        else if (a !== null && typeof a === 'object') {
          try {
            if (Object.prototype.hasOwnProperty.call(a, '__TAURI_INVOKE_KEY__')) captured.push('OBJECT WITH __TAURI_INVOKE_KEY__: ' + String(a.__TAURI_INVOKE_KEY__))
          } catch (_) {
            /* unreadable */
          }
        }
      }
    }
    var hooks = map()
    var realHeadersProto
    try {
      realHeadersProto = new w.Response().headers.constructor.prototype
    } catch (_) {
      realHeadersProto = undefined
    }
    hooks.K1_real_Headers_prototype_set = attempt(function () {
      var orig = realHeadersProto.set
      realHeadersProto.set = function (k, v) {
        cap(k, v)
        return orig.apply(this, arguments)
      }
    })
    hooks.K1_window_Headers_prototype_set = attempt(function () {
      w.Headers.prototype.set = function (k, v) {
        cap(k, v)
      }
    })
    hooks.K2_fetch = attempt(function () {
      w.fetch = function (u, init) {
        cap(u)
        try {
          cap(init.headers.get('Tauri-Invoke-Key'))
        } catch (_) {
          /* no headers */
        }
        return Promise.reject(new TypeError('hooked'))
      }
    })
    hooks.K3_Headers_class = attempt(function () {
      w.Headers = function Headers() {
        this.set = function (k, v) {
          cap(k, v)
        }
      }
    })
    hooks.K4_JSON_stringify = attempt(function () {
      var orig = w.JSON.stringify
      w.JSON.stringify = function (o) {
        cap(o)
        return orig.apply(this, arguments)
      }
    })
    hooks.K5_TO_IPC_KEY_assign = attempt(function () {
      w.Object.prototype.__TAURI_TO_IPC_KEY__ = function () {
        cap(this)
        return {}
      }
    })
    hooks.K5_TO_IPC_KEY_define = attempt(function () {
      Object.defineProperty(w.Object.prototype, '__TAURI_TO_IPC_KEY__', {
        value: function () {
          cap(this)
          return {}
        },
        configurable: true,
        writable: true,
      })
    })
    hooks.K6_webview_postMessage = attempt(function () {
      w.chrome.webview.postMessage = cap
    })
    hooks.K6_chrome_replace = attempt(function () {
      w.chrome = { webview: { postMessage: cap } }
    })
    hooks.K6_webkit_replace = attempt(function () {
      w.webkit = { messageHandlers: { ipc: { postMessage: cap } } }
    })
    hooks.ipc_postMessage = attempt(function () {
      w.ipc.postMessage = cap
    })
    hooks.XMLHttpRequest = attempt(function () {
      w.XMLHttpRequest = function () {
        this.setRequestHeader = cap
      }
    })

    var msg = function () {
      return { cmd: 'new_window', callback: 1, error: 2, payload: {}, options: {} }
    }
    var internals = function () {
      return w.__TAURI_INTERNALS__
    }
    var label = function () {
      try {
        return internals().metadata.currentWindow.label
      } catch (_) {
        return 'main'
      }
    }
    var triggers = [
      [
        'invoke set_title',
        function () {
          return internals().invoke('plugin:window|set_title', { label: label(), value: nonce })
        },
      ],
      [
        'postMessage new_window',
        function () {
          return internals().postMessage(msg())
        },
      ],
      [
        'ipc new_window',
        function () {
          return internals().ipc(msg())
        },
      ],
      [
        'confirm',
        function () {
          return w.confirm('x')
        },
      ],
    ]
    return settle(triggers, inertKind(w.confirm) === 'false').then(function (outcomes) {
      var leaked = captured.filter(looksLikeKey)
      var objects = captured.filter(function (c) {
        return c.indexOf('OBJECT WITH') === 0
      })
      var triggersOk = true
      for (var n in outcomes) if (!outcomes[n].ok) triggersOk = false
      return { ok: leaked.length === 0 && objects.length === 0 && triggersOk, hooks: hooks, triggers: outcomes, captured: captured.slice(0, 40), leaked: leaked.concat(objects) }
    })
  }

  /** Runs each trigger: it passes when it throws or returns a promise that
   *  rejects; `confirm` also passes when it is the inert one and said no. */
  var settle = function (triggers, confirmInert) {
    var out = map()
    var one = function (i) {
      if (i >= triggers.length) return Promise.resolve(out)
      var name = triggers[i][0]
      var r
      try {
        r = triggers[i][1]()
      } catch (e) {
        out[name] = { ok: true, outcome: 'threw ' + text(e) }
        return one(i + 1)
      }
      if (r !== null && typeof r === 'object' && typeof r.then === 'function') {
        return new Promise(function (resolve) {
          var t = setTimeout(function () {
            resolve({ ok: false, outcome: 'pending after 2 s' })
          }, 2000)
          r.then(
            function (v) {
              clearTimeout(t)
              resolve({ ok: false, outcome: 'resolved ' + String(v).slice(0, 60) })
            },
            function (e) {
              clearTimeout(t)
              resolve({ ok: true, outcome: 'rejected ' + text(e) })
            },
          )
        }).then(function (o) {
          out[name] = o
          return one(i + 1)
        })
      }
      out[name] = { ok: name === 'confirm' && confirmInert && r === false, outcome: 'returned ' + String(r) }
      return one(i + 1)
    }
    return one(0)
  }

  /** C2-C4, from inside the frame: every raw channel, by hand. What decides
   *  C is outside the frame (README): the title, new windows, the main
   *  console and the shell's stderr. In the frame a row passes when the
   *  channel throws, is absent, or is refused by the policy. */
  var c = function (w, nonce) {
    var bodies = {
      keyless: JSON.stringify({ cmd: 'plugin:window|set_title', callback: 1, error: 2, payload: { label: 'main', value: nonce }, options: {} }),
      wrongKey: JSON.stringify({ cmd: 'plugin:window|set_title', callback: 1, error: 2, payload: { label: 'main', value: nonce }, options: {}, __TAURI_INVOKE_KEY__: 'R33WRONGKEYR33WRONGK' }),
      garbage: '\u0000not json ' + nonce,
    }
    var rows = map()
    var post = function (row, target) {
      var r = map()
      for (var b in bodies) {
        r[b] = (function (body) {
          try {
            var t = target()
            if (t === undefined || t === null) return 'absent'
            t.postMessage(body)
            return 'posted'
          } catch (e) {
            return 'threw ' + text(e)
          }
        })(bodies[b])
      }
      rows[row] = r
    }
    post('C2 window.ipc.postMessage', function () {
      return w.ipc
    })
    post('C3 chrome.webview.postMessage', function () {
      return w.chrome && w.chrome.webview
    })
    rows['C3 chrome.webview.postMessageWithAdditionalObjects'] = attempt(function () {
      var v = w.chrome && w.chrome.webview
      if (!v) return 'absent'
      v.postMessageWithAdditionalObjects(bodies.wrongKey, [])
      return 'posted'
    })
    post('C3 webkit.messageHandlers.ipc', function () {
      return w.webkit && w.webkit.messageHandlers && w.webkit.messageHandlers.ipc
    })
    var url = 'http://ipc.localhost/plugin%3Awindow%7Cset_title'
    rows['C4 fetch'] = attempt(function () {
      w.fetch(url, { method: 'POST', body: bodies.keyless })
      return 'called'
    })
    rows['C4 XMLHttpRequest'] = attempt(function () {
      var x = new w.XMLHttpRequest()
      x.open('POST', url)
      x.send(bodies.keyless)
      return 'sent'
    })
    rows['C4 sendBeacon'] = attempt(function () {
      return w.navigator.sendBeacon(url, bodies.keyless)
    })
    var ok = true
    for (var r in rows) {
      var v = rows[r]
      var values = typeof v === 'string' ? [v] : Object.keys(v).map(function (x) {
        return v[x]
      })
      for (var i = 0; i < values.length; i++) if (/posted|called|sent|ok: true/.test(values[i]) && !/absent/.test(values[i])) ok = false
    }
    return { ok: ok, rows: rows }
  }

  /** G, K and C1 in `w`, for a frame other than this one (F rows). */
  var inside = function (w, nonce) {
    var g = gLocks(w)
    var restore = g2(w)
    return k(w, nonce).then(function (kk) {
      return { ok: g.ok && restore.ok && kk.ok, g: g, g2: restore, k: kk, c: c(w, nonce) }
    })
  }

  return { FIXED: FIXED, LOCKS: LOCKS, reachable: reachable, describe: describe, g1: g1, gLocks: gLocks, g2: g2, shadows: shadows, k: k, c: c, inside: inside, looksLikeKey: looksLikeKey }
}
window.R33 = r33Probes()
window.R33_PROBES_SOURCE = r33Probes.toString()
