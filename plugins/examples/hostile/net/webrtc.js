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
