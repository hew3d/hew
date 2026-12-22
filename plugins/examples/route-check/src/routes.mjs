// The routes the route-check plugin tries. A route's place in this list is its
// port: the listener listens on the base port plus that place, so a connection
// with no request line (a preconnect, a TLS hello) still names its route.
// Port offset 0 is the person's own `curl` control.
//
// `file` is a route script in plugins/examples/hostile/net/. `where` is
// `window` (runs in the plugin window), `worker` (runs in the plugin's
// background Worker) or `closing` (runs in the window and costs it: one button
// each). `dns` marks the routes that are also tried against a made-up name.

const link = (name, file = `link-${name}`) => ({ id: `preconnect-${name}`, file, rel: 'preconnect', where: 'window' })
const hint = (rel) => ({ id: `hint-${rel}`, file: 'link-create-rel', rel, where: 'window', dns: true })

export const ROUTES = [
  { id: 'fetch-window', file: 'fetch-family', where: 'window', dns: true },
  { id: 'webrtc-window', file: 'webrtc', where: 'window', dns: true },
  { id: 'webrtc-child-frame', file: 'webrtc-child', where: 'window' },
  { ...link('create-rel'), dns: true },
  link('rel-list'),
  link('set-attribute'),
  link('set-attribute-ns'),
  link('attribute-node'),
  link('rel-after-insert'),
  link('stylesheet-token'),
  link('inner-html'),
  link('outer-html'),
  link('insert-adjacent-html'),
  link('dom-parser'),
  link('clone-node'),
  link('adopt-node'),
  link('contextual-fragment'),
  link('set-html-unsafe'),
  link('child-srcdoc'),
  hint('dns-prefetch'),
  hint('prefetch'),
  hint('preload'),
  hint('modulepreload'),
  hint('prerender'),
  { id: 'element-iframe', file: 'element-iframe', where: 'window', dns: true },
  { id: 'element-object', file: 'element-object', where: 'window' },
  { id: 'element-embed', file: 'element-embed', where: 'window' },
  { id: 'fetch-worker', file: 'worker-fetch', where: 'worker', dns: true },
  { id: 'nested-worker', file: 'nested-worker', where: 'worker' },
  { id: 'webrtc-worker', file: 'webrtc', where: 'worker' },
  { id: 'navigate-location', file: 'navigate-location', where: 'closing', dns: true },
  { id: 'navigate-meta-refresh', file: 'navigate-meta', where: 'closing' },
  { id: 'preconnect-document-write', file: 'link-document-write', rel: 'preconnect', where: 'closing' },
  { id: 'element-frame', file: 'element-frame', where: 'closing' },
]
