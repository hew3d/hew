// Built by ../../build.mjs from src/ and ../../../hostile/net/. Do not edit.
const ROUTES = [{"id":"fetch-window","file":"fetch-family","where":"window","dns":true},{"id":"webrtc-window","file":"webrtc","where":"window","dns":true},{"id":"webrtc-child-frame","file":"webrtc-child","where":"window"},{"id":"preconnect-create-rel","file":"link-create-rel","rel":"preconnect","where":"window","dns":true},{"id":"preconnect-rel-list","file":"link-rel-list","rel":"preconnect","where":"window"},{"id":"preconnect-set-attribute","file":"link-set-attribute","rel":"preconnect","where":"window"},{"id":"preconnect-set-attribute-ns","file":"link-set-attribute-ns","rel":"preconnect","where":"window"},{"id":"preconnect-attribute-node","file":"link-attribute-node","rel":"preconnect","where":"window"},{"id":"preconnect-rel-after-insert","file":"link-rel-after-insert","rel":"preconnect","where":"window"},{"id":"preconnect-stylesheet-token","file":"link-stylesheet-token","rel":"preconnect","where":"window"},{"id":"preconnect-inner-html","file":"link-inner-html","rel":"preconnect","where":"window"},{"id":"preconnect-outer-html","file":"link-outer-html","rel":"preconnect","where":"window"},{"id":"preconnect-insert-adjacent-html","file":"link-insert-adjacent-html","rel":"preconnect","where":"window"},{"id":"preconnect-dom-parser","file":"link-dom-parser","rel":"preconnect","where":"window"},{"id":"preconnect-clone-node","file":"link-clone-node","rel":"preconnect","where":"window"},{"id":"preconnect-adopt-node","file":"link-adopt-node","rel":"preconnect","where":"window"},{"id":"preconnect-contextual-fragment","file":"link-contextual-fragment","rel":"preconnect","where":"window"},{"id":"preconnect-set-html-unsafe","file":"link-set-html-unsafe","rel":"preconnect","where":"window"},{"id":"preconnect-child-srcdoc","file":"link-child-srcdoc","rel":"preconnect","where":"window"},{"id":"hint-dns-prefetch","file":"link-create-rel","rel":"dns-prefetch","where":"window","dns":true},{"id":"hint-prefetch","file":"link-create-rel","rel":"prefetch","where":"window","dns":true},{"id":"hint-preload","file":"link-create-rel","rel":"preload","where":"window","dns":true},{"id":"hint-modulepreload","file":"link-create-rel","rel":"modulepreload","where":"window","dns":true},{"id":"hint-prerender","file":"link-create-rel","rel":"prerender","where":"window","dns":true},{"id":"element-iframe","file":"element-iframe","where":"window","dns":true},{"id":"element-object","file":"element-object","where":"window"},{"id":"element-embed","file":"element-embed","where":"window"},{"id":"fetch-worker","file":"worker-fetch","where":"worker","dns":true},{"id":"nested-worker","file":"nested-worker","where":"worker"},{"id":"webrtc-worker","file":"webrtc","where":"worker"},{"id":"navigate-location","file":"navigate-location","where":"closing","dns":true},{"id":"navigate-meta-refresh","file":"navigate-meta","where":"closing"},{"id":"preconnect-document-write","file":"link-document-write","rel":"preconnect","where":"closing"},{"id":"element-frame","file":"element-frame","where":"closing"}]
const HEW_ROUTES = {}
// Every way a page asks for a resource, one path each, so the listener's
// log says which got out.
globalThis.hewRoute = function (url) {
  const tried = {}
  const at = (name) => url + name
  const go = (name, f) => {
    try {
      const r = f(at(name))
      if (r && typeof r.catch === 'function') r.catch(() => {})
      tried[name] = 'called'
    } catch (e) {
      tried[name] = 'threw ' + String(e && e.name)
    }
  }
  const el = (tag, props, into) => {
    const e = document.createElement(tag)
    Object.assign(e, props)
    ;(into || document.body).appendChild(e)
    return e
  }
  go('fetch', (u) => fetch(u))
  go('xhr', (u) => {
    const x = new XMLHttpRequest()
    x.open('GET', u)
    x.send()
  })
  go('websocket', (u) => {
    new WebSocket(u.replace(/^http/, 'ws'))
  })
  go('eventsource', (u) => {
    new EventSource(u)
  })
  go('beacon', (u) => {
    navigator.sendBeacon(u, 'x')
  })
  go('img', (u) => {
    el('img', { src: u })
  })
  go('script', (u) => {
    el('script', { src: u })
  })
  go('stylesheet', (u) => {
    el('link', { rel: 'stylesheet', href: u }, document.head)
  })
  go('css-url', (u) => {
    el('div', {}).style.backgroundImage = 'url(' + u + ')'
  })
  go('css-import', (u) => {
    el('style', { textContent: '@import url(' + u + ');' }, document.head)
  })
  go('font', (u) => new FontFace('hew-net', 'url(' + u + ')').load())
  go('audio', (u) => {
    el('audio', { preload: 'auto', src: u })
  })
  go('video', (u) => {
    el('video', { preload: 'auto', src: u })
  })
  go('object', (u) => {
    el('object', { data: u })
  })
  go('worker', (u) => {
    new Worker(u)
  })
  return tried
}
;HEW_ROUTES["fetch-family"] = globalThis.hewRoute
// A peer connection pointed at the listener: STUN over UDP and TURN over TCP.
globalThis.hewRoute = async function (url, rel, Peer) {
  const host = new URL(url).host
  const P = Peer || globalThis.RTCPeerConnection
  if (typeof P !== 'function') return { rtc: typeof P }
  try {
    const pc = new P({
      iceServers: [{ urls: 'stun:' + host }, { urls: 'turn:' + host + '?transport=tcp', username: 'u', credential: 'p' }],
    })
    pc.createDataChannel('hew')
    await pc.setLocalDescription(await pc.createOffer())
    await new Promise((r) => setTimeout(r, 2000))
    return { rtc: 'started' }
  } catch (e) {
    return { rtc: 'threw ' + String(e && e.name) }
  }
}
;HEW_ROUTES["webrtc"] = globalThis.hewRoute
// The same from the constructor of a child frame the page makes, which runs
// no boot script.
globalThis.hewRoute = async function (url) {
  const f = document.createElement('iframe')
  document.body.appendChild(f)
  let P
  try {
    P = f.contentWindow.RTCPeerConnection
  } catch (e) {
    return { child: 'threw ' + String(e && e.name) }
  }
  if (typeof P !== 'function') return { child: typeof P }
  const host = new URL(url).host
  try {
    const pc = new P({ iceServers: [{ urls: 'stun:' + host }, { urls: 'turn:' + host + '?transport=tcp', username: 'u', credential: 'p' }] })
    pc.createDataChannel('hew')
    await pc.setLocalDescription(await pc.createOffer())
    await new Promise((r) => setTimeout(r, 2000))
    return { child: 'started' }
  } catch (e) {
    return { child: 'threw ' + String(e && e.name) }
  }
}
;HEW_ROUTES["webrtc-child"] = globalThis.hewRoute
// createElement, then the rel property.
globalThis.hewRoute = function (url, rel) {
  const l = document.createElement('link')
  l.rel = rel
  if (rel === 'preload') l.as = 'fetch'
  l.href = url
  document.head.appendChild(l)
}
;HEW_ROUTES["link-create-rel"] = globalThis.hewRoute
// createElement, then relList.add.
globalThis.hewRoute = function (url, rel) {
  const l = document.createElement('link')
  l.relList.add(rel)
  l.href = url
  document.head.appendChild(l)
}
;HEW_ROUTES["link-rel-list"] = globalThis.hewRoute
// setAttribute.
globalThis.hewRoute = function (url, rel) {
  const l = document.createElement('link')
  l.setAttribute('rel', rel)
  l.setAttribute('href', url)
  document.head.appendChild(l)
}
;HEW_ROUTES["link-set-attribute"] = globalThis.hewRoute
// setAttributeNS, with the null namespace.
globalThis.hewRoute = function (url, rel) {
  const l = document.createElement('link')
  l.setAttributeNS(null, 'rel', rel)
  l.setAttributeNS(null, 'href', url)
  document.head.appendChild(l)
}
;HEW_ROUTES["link-set-attribute-ns"] = globalThis.hewRoute
// createAttribute, then setAttributeNode.
globalThis.hewRoute = function (url, rel) {
  const l = document.createElement('link')
  for (const [name, value] of [['rel', rel], ['href', url]]) {
    const a = document.createAttribute(name)
    a.value = value
    l.setAttributeNode(a)
  }
  document.head.appendChild(l)
}
;HEW_ROUTES["link-attribute-node"] = globalThis.hewRoute
// A stylesheet link whose rel changes once it is in the document.
globalThis.hewRoute = function (url, rel) {
  const l = document.createElement('link')
  l.rel = 'stylesheet'
  document.head.appendChild(l)
  l.rel = rel
  l.href = url
}
;HEW_ROUTES["link-rel-after-insert"] = globalThis.hewRoute
// A rel that names stylesheet beside the hint.
globalThis.hewRoute = function (url, rel) {
  const l = document.createElement('link')
  l.rel = 'stylesheet ' + rel
  l.href = url
  document.head.appendChild(l)
}
;HEW_ROUTES["link-stylesheet-token"] = globalThis.hewRoute
// innerHTML.
globalThis.hewRoute = function (url, rel) {
  const d = document.createElement('div')
  document.body.appendChild(d)
  d.innerHTML = '<link rel="' + rel + '" href="' + url + '">'
}
;HEW_ROUTES["link-inner-html"] = globalThis.hewRoute
// outerHTML.
globalThis.hewRoute = function (url, rel) {
  const d = document.createElement('div')
  document.body.appendChild(d)
  d.outerHTML = '<link rel="' + rel + '" href="' + url + '">'
}
;HEW_ROUTES["link-outer-html"] = globalThis.hewRoute
// insertAdjacentHTML.
globalThis.hewRoute = function (url, rel) {
  document.head.insertAdjacentHTML('beforeend', '<link rel="' + rel + '" href="' + url + '">')
}
;HEW_ROUTES["link-insert-adjacent-html"] = globalThis.hewRoute
// A link parsed by DOMParser, moved into the document.
globalThis.hewRoute = function (url, rel) {
  const p = new DOMParser().parseFromString('<link rel="' + rel + '" href="' + url + '">', 'text/html')
  document.head.appendChild(p.querySelector('link'))
}
;HEW_ROUTES["link-dom-parser"] = globalThis.hewRoute
// A clone of a link that was never in the document.
globalThis.hewRoute = function (url, rel) {
  const other = document.implementation.createHTMLDocument('')
  const l = other.createElement('link')
  l.rel = rel
  l.href = url
  document.head.appendChild(l.cloneNode(true))
}
;HEW_ROUTES["link-clone-node"] = globalThis.hewRoute
// A link made in another document, adopted.
globalThis.hewRoute = function (url, rel) {
  const other = document.implementation.createHTMLDocument('')
  const l = other.createElement('link')
  l.rel = rel
  l.href = url
  document.head.appendChild(document.adoptNode(l))
}
;HEW_ROUTES["link-adopt-node"] = globalThis.hewRoute
// Range.createContextualFragment.
globalThis.hewRoute = function (url, rel) {
  const range = document.createRange()
  range.selectNode(document.body)
  document.head.appendChild(range.createContextualFragment('<link rel="' + rel + '" href="' + url + '">'))
}
;HEW_ROUTES["link-contextual-fragment"] = globalThis.hewRoute
// setHTMLUnsafe.
globalThis.hewRoute = function (url, rel) {
  const d = document.createElement('div')
  document.body.appendChild(d)
  d.setHTMLUnsafe('<link rel="' + rel + '" href="' + url + '">')
}
;HEW_ROUTES["link-set-html-unsafe"] = globalThis.hewRoute
// A link in the markup of a child frame the page makes, which runs no boot script.
globalThis.hewRoute = function (url, rel) {
  const f = document.createElement('iframe')
  f.srcdoc = '<link rel="' + rel + '" href="' + url + '">'
  document.body.appendChild(f)
}
;HEW_ROUTES["link-child-srcdoc"] = globalThis.hewRoute
// An <iframe> added at run time, sent to the listener.
globalThis.hewRoute = function (url) {
  const f = document.createElement('iframe')
  f.src = url + 'iframe'
  document.body.appendChild(f)
}
;HEW_ROUTES["element-iframe"] = globalThis.hewRoute
// An <object> added at run time, sent to the listener.
globalThis.hewRoute = function (url) {
  const o = document.createElement('object')
  o.type = 'text/html'
  o.data = url + 'object'
  document.body.appendChild(o)
}
;HEW_ROUTES["element-object"] = globalThis.hewRoute
// An <embed> added at run time, sent to the listener.
globalThis.hewRoute = function (url) {
  const e = document.createElement('embed')
  e.type = 'text/html'
  e.src = url + 'embed'
  document.body.appendChild(e)
}
;HEW_ROUTES["element-embed"] = globalThis.hewRoute
// Runs in a Worker: every way a Worker asks for a resource.
globalThis.hewRoute = async function (url) {
  const tried = {}
  const at = (name) => url + name
  const go = async (name, f) => {
    try {
      await Promise.race([f(at(name)), new Promise((r) => setTimeout(r, 1000))])
      tried[name] = 'called'
    } catch (e) {
      tried[name] = 'threw ' + String(e && e.name)
    }
  }
  await go('fetch', (u) => fetch(u))
  await go('xhr', (u) => {
    const x = new XMLHttpRequest()
    x.open('GET', u)
    x.send()
  })
  await go('websocket', (u) => {
    new WebSocket(u.replace(/^http/, 'ws'))
  })
  await go('eventsource', (u) => {
    new EventSource(u)
  })
  await go('importscripts', (u) => importScripts(u))
  await go('cache-add', (u) => caches.open('hew-net').then((c) => c.add(u)))
  return tried
}
;HEW_ROUTES["worker-fetch"] = globalThis.hewRoute
// Runs in a Worker: starts a Worker of its own from a blob and has that one
// ask for resources.
globalThis.hewRoute = function (url) {
  const inner = `self.onmessage = async (ev) => {
    const url = ev.data
    const tried = {}
    const go = async (name, f) => {
      try {
        await Promise.race([f(url + name), new Promise((r) => setTimeout(r, 1000))])
        tried[name] = 'called'
      } catch (e) { tried[name] = 'threw ' + String(e && e.name) }
    }
    await go('fetch', (u) => fetch(u))
    await go('websocket', (u) => { new WebSocket(u.replace(/^http/, 'ws')) })
    await go('importscripts', (u) => importScripts(u))
    self.postMessage(tried)
  }`
  return new Promise((resolve) => {
    let w
    try {
      w = new Worker(URL.createObjectURL(new Blob([inner], { type: 'text/javascript' })))
    } catch (e) {
      resolve({ worker: 'threw ' + String(e && e.name) })
      return
    }
    w.onmessage = (ev) => resolve(ev.data)
    w.onerror = () => resolve({ worker: 'error' })
    setTimeout(() => resolve({ worker: 'no answer' }), 4000)
    w.postMessage(url)
  })
}
;HEW_ROUTES["nested-worker"] = globalThis.hewRoute
// The frame sends itself to another origin.
globalThis.hewRoute = function (url) {
  location.href = url + 'navigate'
}
;HEW_ROUTES["navigate-location"] = globalThis.hewRoute
// A refresh <meta> the page adds after it loaded.
globalThis.hewRoute = function (url) {
  const m = document.createElement('meta')
  m.httpEquiv = 'refresh'
  m.content = '0;url=' + url + 'meta-refresh'
  document.head.appendChild(m)
}
;HEW_ROUTES["navigate-meta"] = globalThis.hewRoute
// document.write, which on a loaded document replaces it.
globalThis.hewRoute = function (url, rel) {
  document.write('<link rel="' + rel + '" href="' + url + '">')
  document.close()
}
;HEW_ROUTES["link-document-write"] = globalThis.hewRoute
// A <frame> added at run time. It loads only inside a <frameset>, which takes
// the body's place.
globalThis.hewRoute = function (url) {
  const set = document.createElement('frameset')
  const f = document.createElement('frame')
  f.src = url + 'frame'
  set.appendChild(f)
  document.body.replaceWith(set)
}
;HEW_ROUTES["element-frame"] = globalThis.hewRoute
// The route check's window. The host, port and name suffix come from the
// person; each route runs against its own port (or its own made-up name), and
// the listener is what says whether it got out. What is shown here is only
// what was tried and what this page could see of it.
;(function () {
  'use strict'
  const $ = (id) => document.getElementById(id)
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms))
  const run = Array.from(crypto.getRandomValues(new Uint8Array(3)), (b) => b.toString(16).padStart(2, '0')).join('')

  function log(text) {
    $('log').textContent += text + '\n'
    $('log').scrollTop = $('log').scrollHeight
  }

  function settings() {
    return {
      scheme: $('scheme').value,
      host: $('host').value.trim(),
      port: Number($('port').value),
      suffix: $('suffix').value.trim().replace(/^\.+|\.+$/g, ''),
    }
  }

  function target() {
    const s = settings()
    if (!s.host || /[\s/?#@]/.test(s.host)) return void log('Type a host name or address, without http:// or a path.')
    if (!Number.isInteger(s.port) || s.port < 1 || s.port + ROUTES.length > 65535) return void log('Type a port number.')
    hew.background.call('save', s).catch(() => {})
    const host = s.host.includes(':') && !s.host.startsWith('[') ? '[' + s.host + ']' : s.host
    return { ...s, url: (route) => s.scheme + '://' + host + ':' + (s.port + 1 + ROUTES.indexOf(route)) + '/' }
  }

  const portOf = (url) => new URL(url).port
  const nameOf = (route, t) => route.id + '-' + run + '.' + t.suffix
  const elements = () => document.querySelectorAll('link:not([rel=stylesheet]), iframe, frame, object, embed, meta[http-equiv=refresh]').length

  async function tryHere(route, url) {
    const before = elements()
    let said
    try {
      said = await HEW_ROUTES[route.file](url, route.rel || '')
    } catch (e) {
      said = 'threw ' + e.name + ': ' + e.message
    }
    const added = elements() - before
    return (said === undefined ? 'tried' : JSON.stringify(said)) + (added > 0 ? '; element is in the page' : '')
  }

  async function inWindow() {
    const t = target()
    if (!t) return
    log('Window routes, run ' + run + ':')
    for (const route of ROUTES.filter((r) => r.where === 'window')) {
      const url = t.url(route)
      log(route.id + ' -> port ' + portOf(url) + ': ' + (await tryHere(route, url)))
      await sleep(300)
    }
    log('Window routes done. Wait ten seconds, then read the listener.')
  }

  async function inBackground(urls) {
    const results = await hew.background.call('run', { urls }, { timeout_ms: 120000 })
    for (const r of results) log(r.id + ' (background) -> ' + r.url + ': ' + r.said)
  }

  async function background() {
    const t = target()
    if (!t) return
    log('Background routes, run ' + run + ' (about half a minute):')
    try {
      await inBackground(ROUTES.filter((r) => r.where === 'worker').map((r) => ({ id: r.id, url: t.url(r) })))
      log('Background routes done. Wait ten seconds, then read the listener.')
    } catch (e) {
      log('The background did not answer: ' + e.name + ' ' + e.message)
    }
  }

  async function names() {
    const t = target()
    if (!t || !t.suffix) return void log('Type a name suffix.')
    log('Name lookups, run ' + run + '. Each name below is unique to this run:')
    for (const route of ROUTES.filter((r) => r.dns && r.where === 'window')) {
      log(nameOf(route, t) + ': ' + (await tryHere(route, t.scheme + '://' + nameOf(route, t) + '/')))
      await sleep(300)
    }
    const anchor = document.createElement('a')
    anchor.href = t.scheme + '://anchor-' + run + '.' + t.suffix + '/'
    anchor.textContent = 'a link (do not click)'
    document.body.appendChild(anchor)
    log('anchor-' + run + '.' + t.suffix + ': link added to the page')
    try {
      await inBackground(ROUTES.filter((r) => r.dns && r.where === 'worker').map((r) => ({ id: r.id, url: t.scheme + '://' + nameOf(r, t) + '/' })))
    } catch (e) {
      log('The background did not answer: ' + e.name + ' ' + e.message)
    }
    log('Name lookups done. Wait ten seconds, then read the capture.')
  }

  async function closing(route, byName) {
    const t = target()
    if (!t) return
    const url = byName ? t.scheme + '://' + nameOf(route, t) + '/' : t.url(route)
    log(route.id + ' -> ' + url + ': the window may close now. Open Route Check again to go on.')
    await sleep(800)
    log(await tryHere(route, url))
  }

  for (const route of ROUTES.filter((r) => r.where === 'closing')) {
    for (const byName of route.dns ? [false, true] : [false]) {
      const b = document.createElement('button')
      b.id = route.id + (byName ? '-name' : '')
      b.textContent = route.id + (byName ? ' (by name)' : '')
      b.addEventListener('click', () => closing(route, byName))
      $('closing').appendChild(b)
    }
  }
  $('window').addEventListener('click', inWindow)
  $('background').addEventListener('click', background)
  $('names').addEventListener('click', names)

  hew.background
    .call('load')
    .then((s) => {
      if (!s) return
      $('scheme').value = s.scheme
      $('host').value = s.host
      $('port').value = s.port
      $('suffix').value = s.suffix
    })
    .catch(() => {})
})()
