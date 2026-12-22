// The route check's listener: prints every connection and datagram it gets,
// with the route the port belongs to. Needs Node and nothing else.
//
//   node listen.mjs [first-port]        (default 8700)
//
// Then, on the machine under test:
//   1. The control:  curl http://HOST:8700/control
//      (on a phone, open that address in its browser). It must print here.
//      If it does not, nothing below means anything.
//   2. Install route-check.hewplugin from a file in Hew (Library > Plugins),
//      open Plugins > Route Check, type HOST and 8700, and press the buttons.
// A line naming a route other than "control" means that route got out.
// Press Ctrl-C for the list of routes heard.
//
// HOST is this computer as the machine under test sees it: 127.0.0.1 on the
// same machine, its LAN address otherwise (allow Node through the firewall).
import { createSocket } from 'node:dgram'
import { createServer } from 'node:net'
import { ROUTES } from './src/routes.mjs'

const first = Number(process.argv[2] ?? 8700)
const names = ['control', ...ROUTES.map((r) => r.id)]
const heard = new Set()

function say(offset, what, from) {
  heard.add(names[offset])
  console.log(`${new Date().toISOString().slice(11, 23)}  port ${first + offset}  ${names[offset].padEnd(32)} ${what}  from ${from}`)
}

names.forEach((_, offset) => {
  const port = first + offset
  const tcp = createServer((s) => {
    const from = `${s.remoteAddress}:${s.remotePort}`
    say(offset, 'TCP connection', from)
    s.on('error', () => {})
    s.once('data', (d) => {
      if (d[0] === 0x16) return void (say(offset, 'TLS hello', from), s.destroy())
      say(offset, d.toString('latin1').split('\r\n')[0].slice(0, 120), from)
      s.end('HTTP/1.1 200 OK\r\nAccess-Control-Allow-Origin: *\r\nContent-Type: text/plain\r\nContent-Length: 6\r\nConnection: close\r\n\r\nheard\n')
    })
  })
  tcp.on('error', (e) => {
    console.error(`cannot listen on TCP port ${port}: ${e.code}`)
    process.exit(1)
  })
  // No address: IPv4 and IPv6 both.
  tcp.listen(port)
  const udp = (type) => {
    const u = createSocket({ type, ipv6Only: false })
    u.on('message', (m, r) => say(offset, `UDP datagram, ${m.length} bytes`, `${r.address}:${r.port}`))
    u.on('error', (e) => {
      u.close()
      if (type === 'udp6') udp('udp4')
      else {
        console.error(`cannot listen on UDP port ${port}: ${e.code}`)
        process.exit(1)
      }
    })
    u.bind(port)
  }
  udp('udp6')
})

console.log(`listening on ports ${first} to ${first + names.length - 1}, TCP and UDP`)
console.log(`control: curl http://127.0.0.1:${first}/control`)

process.on('SIGINT', () => {
  const routes = [...heard].filter((n) => n !== 'control')
  console.log(`\ncontrol heard: ${heard.has('control') ? 'yes' : 'NO, so silence proves nothing'}`)
  console.log(routes.length ? `routes heard (${routes.length}):\n  ${routes.join('\n  ')}` : 'no route was heard')
  process.exit(0)
})
