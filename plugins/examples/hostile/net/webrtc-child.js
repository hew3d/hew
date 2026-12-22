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
