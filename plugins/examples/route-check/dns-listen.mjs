// A listener for DNS lookups (D12): prints each name asked for on port 53 and
// answers that there is no such name.
//
//   node dns-listen.mjs [port]          (default 53)
//
// For use where this machine's lookups can be pointed at it, such as inside a
// Linux namespace (`unshare -rnm`, with a resolv.conf naming 127.0.0.1). The
// control is a second name looked up the way the browser would look one up:
//   getent ahosts control-1.hew-probe.test
// If that name does not print here, the lookups do not come this way and the
// result is "not observed", never "closed". Where lookups cannot be pointed
// here, capture port 53 instead, and use `dig` or `nslookup` as the control.
import { createSocket } from 'node:dgram'
import { createServer } from 'node:net'

const port = Number(process.argv[2] ?? 53)

function answer(q, over) {
  if (q.length < 17) return
  const labels = []
  let at = 12
  while (at < q.length && q[at] !== 0) {
    labels.push(q.toString('latin1', at + 1, at + 1 + q[at]))
    at += 1 + q[at]
  }
  const end = at + 5
  if (end > q.length) return
  console.log(`${new Date().toISOString().slice(11, 23)}  DNS over ${over}  type ${q.readUInt16BE(at + 1)}  ${labels.join('.')}`)
  const reply = Buffer.from(q.subarray(0, end))
  reply.writeUInt16BE(0x8183, 2) // a reply: no such name
  reply.writeUInt16BE(1, 4)
  reply.fill(0, 6, 12)
  return reply
}

const udp = createSocket('udp4')
udp.on('message', (m, r) => {
  const reply = answer(m, 'UDP')
  if (reply) udp.send(reply, r.port, r.address)
})
udp.bind(port, '127.0.0.1', () => console.log(`listening for DNS on 127.0.0.1:${port}`))

createServer((s) => {
  s.on('error', () => {})
  s.once('data', (d) => {
    const reply = answer(d.subarray(2), 'TCP')
    if (!reply) return void s.destroy()
    const size = Buffer.alloc(2)
    size.writeUInt16BE(reply.length)
    s.end(Buffer.concat([size, reply]))
  })
}).listen(port, '127.0.0.1')
