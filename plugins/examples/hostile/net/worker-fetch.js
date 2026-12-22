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
