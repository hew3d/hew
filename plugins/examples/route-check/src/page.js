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
