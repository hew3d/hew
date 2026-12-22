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
