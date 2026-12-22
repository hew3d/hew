// Every member the engine has on the classes a node can be made, changed or
// put somewhere through: `{ Class: { member: state } }`, a static one as
// `static name`. `state` is `replaced` where the boot script has put its own
// in place of what the driver kept from before it ran, else `engine`.
globalThis.hewRoute = function (url, cell) {
  const names = JSON.parse(cell)
  for (const n of Object.getOwnPropertyNames(globalThis)) if (/(?:Parser|Processor)$/.test(n) && names.indexOf(n) < 0) names.push(n)
  const kept = globalThis.__hew_plain
  const out = {}
  for (const n of names) {
    const cls = globalThis[n]
    if (typeof cls !== 'function') continue
    out[n] = {}
    for (const [owner, prefix] of [
      [cls.prototype, ''],
      [cls, 'static '],
    ]) {
      if (!owner) continue
      for (const key of Reflect.ownKeys(owner)) {
        const name = typeof key === 'symbol' ? '@' + key.description : key
        if (prefix && (name === 'prototype' || name === 'length' || name === 'name')) continue
        const d = Object.getOwnPropertyDescriptor(owner, key)
        // Constants hold nothing to call.
        if (typeof d.value === 'number' || typeof d.value === 'string') continue
        let state = 'engine'
        if (kept) for (const part of ['value', 'get', 'set']) if (typeof d[part] === 'function' && kept(n, prefix + name, part) !== d[part]) state = 'replaced'
        out[n][prefix + name] = state
      }
    }
  }
  return out
}
