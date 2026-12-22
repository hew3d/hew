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
