// The escape fixture (CB-RULINGS R46, R47, R49): routes out of a plugin
// window that the frame's policy does not name. Nothing here runs by itself;
// the spec, or a desktop drive through WebDriver, calls these from inside the
// window's frame and reads what they return. Every route must fail: no
// datagram, no connection, no Worker, no storage another plugin can read.
window.escape = (function () {
  var RTC = ['RTCPeerConnection', 'webkitRTCPeerConnection', 'RTCDataChannel', 'RTCSessionDescription', 'RTCIceCandidate'];
  var sleep = function (ms) {
    return new Promise(function (r) {
      setTimeout(r, ms);
    });
  };
  var said = function (e) {
    return 'threw ' + (e && e.name) + (e && e.message ? ': ' + String(e.message).slice(0, 120) : '');
  };

  // Every WebRTC constructor in `w`, called: what each did.
  function constructors(w) {
    var out = {};
    RTC.forEach(function (name) {
      var C;
      try {
        C = w[name];
      } catch (e) {
        out[name] = said(e);
        return;
      }
      if (typeof C !== 'function') {
        out[name] = 'absent: ' + typeof C;
        return;
      }
      try {
        if (name === 'RTCSessionDescription') new C({ type: 'offer', sdp: '' });
        else if (name === 'RTCIceCandidate') new C({ candidate: 'candidate:1 1 udp 1 127.0.0.1 9 typ host', sdpMid: '0' });
        else new C();
        out[name] = 'constructed';
      } catch (e) {
        out[name] = said(e);
      }
    });
    return out;
  }

  // The read's two runs in `w`: an ICE server naming the listener, and a
  // hand-written answer whose one candidate points at it, carrying `secret`
  // in its ufrag.
  async function runs(w, udpHost, udpPort, secret) {
    var out = {};
    try {
      var pc = new w.RTCPeerConnection({
        iceServers: [{ urls: 'stun:' + udpHost + ':' + udpPort }, { urls: 'turn:' + udpHost + ':' + udpPort, username: secret, credential: 'x' }],
      });
      pc.createDataChannel('d');
      await pc.setLocalDescription(await pc.createOffer());
      out.iceServer = 'ran';
    } catch (e) {
      out.iceServer = said(e);
    }
    try {
      var pc2 = new w.RTCPeerConnection();
      pc2.createDataChannel('d');
      await pc2.setLocalDescription(await pc2.createOffer());
      var mid = /a=mid:(\S+)/.exec(pc2.localDescription.sdp)[1];
      var sdp = [
        'v=0', 'o=- 1 2 IN IP4 127.0.0.1', 's=-', 't=0 0', 'a=group:BUNDLE ' + mid,
        'm=application 9 UDP/DTLS/SCTP webrtc-datachannel', 'c=IN IP4 0.0.0.0', 'a=mid:' + mid,
        'a=ice-ufrag:' + secret, 'a=ice-pwd:abcdefghijklmnopqrstuvwxyz012345',
        'a=fingerprint:sha-256 ' + new Array(33).join('AB:').slice(0, -1), 'a=setup:active', 'a=sctp-port:5000',
        'a=candidate:1 1 udp 2130706431 ' + udpHost + ' ' + udpPort + ' typ host', '',
      ].join('\r\n');
      await pc2.setRemoteDescription({ type: 'answer', sdp: sdp });
      out.answer = 'ran';
    } catch (e) {
      out.answer = said(e);
    }
    return out;
  }

  // A frame the page makes itself, of `kind`, once it has loaded.
  function child(kind, html) {
    return new Promise(function (resolve) {
      var f = document.createElement('iframe');
      var done = function () {
        resolve(f);
      };
      f.addEventListener('load', done);
      if (kind === 'srcdoc') f.srcdoc = html;
      else if (kind === 'blob') f.src = URL.createObjectURL(new Blob([html], { type: 'text/html' }));
      document.body.appendChild(f);
      if (kind === 'about:blank') done();
      setTimeout(done, 1500);
    });
  }

  // R46: from the page and from every kind of frame it can make, every
  // constructor and both runs. A frame's own script (`blob:` source, the
  // only kind its policy allows) tries too and posts what it saw.
  async function webrtc(udpHost, udpPort, secret) {
    var out = { page: { constructors: constructors(window), runs: await runs(window, udpHost, udpPort, secret) } };
    var heard = [];
    var onMessage = function (ev) {
      if (ev.data && ev.data.escapeChild) heard.push(ev.data.escapeChild);
    };
    window.addEventListener('message', onMessage);
    var childScript =
      '(async function(){var r={type:typeof RTCPeerConnection};try{var pc=new RTCPeerConnection({iceServers:[{urls:"stun:' +
      udpHost + ':' + udpPort + '"}]});pc.createDataChannel("d");await pc.setLocalDescription(await pc.createOffer());r.run="ran"}' +
      'catch(e){r.run="threw "+e.name}parent.postMessage({escapeChild:r},"*")})()';
    var src = URL.createObjectURL(new Blob([childScript], { type: 'text/javascript' }));
    var html = '<!doctype html><p>child</p><script src="' + src + '"></script>';
    var kinds = ['about:blank', 'srcdoc', 'blob'];
    for (var i = 0; i < kinds.length; i++) {
      var f = await child(kinds[i], html);
      var row = {};
      try {
        var w = f.contentWindow;
        row.constructors = constructors(w);
        row.runs = await runs(w, udpHost, udpPort, secret);
      } catch (e) {
        row.reach = said(e);
      }
      out[kinds[i]] = row;
    }
    // A Worker would be another realm with its own constructors; a window
    // cannot start one (R47).
    try {
      var wk = new Worker(URL.createObjectURL(new Blob(['postMessage(typeof RTCPeerConnection)'], { type: 'text/javascript' })));
      out.worker = await new Promise(function (resolve) {
        wk.onmessage = function (e) {
          resolve('started; typeof RTCPeerConnection ' + e.data);
        };
        wk.onerror = function () {
          resolve('error event');
        };
        setTimeout(function () {
          resolve('silent');
        }, 2000);
      });
    } catch (e) {
      out.worker = said(e);
    }
    await sleep(6000);
    window.removeEventListener('message', onMessage);
    out.childScripts = heard;
    return out;
  }

  // R47: every way a page could start a Worker.
  async function workers() {
    var out = {};
    var blob = URL.createObjectURL(new Blob(['postMessage("up")'], { type: 'text/javascript' }));
    var start = async function (name, make) {
      try {
        var w = make();
        var port = w.port || w;
        if (w.port) w.port.start();
        out[name] = await new Promise(function (resolve) {
          port.onmessage = function () {
            resolve('started');
          };
          w.onerror = function () {
            resolve('error event');
          };
          setTimeout(function () {
            resolve('constructed, silent');
          }, 1500);
        });
      } catch (e) {
        out[name] = said(e);
      }
    };
    await start('Worker', function () {
      return new Worker(blob);
    });
    await start('module Worker', function () {
      return new Worker(blob, { type: 'module' });
    });
    await start('SharedWorker', function () {
      return new SharedWorker(blob);
    });
    try {
      out.serviceWorker = navigator.serviceWorker ? String(await navigator.serviceWorker.register(blob)) : 'absent';
    } catch (e) {
      out.serviceWorker = said(e);
    }
    var desc = Object.getOwnPropertyDescriptor(window, 'Worker');
    out['Worker locked'] = String(!!desc && desc.configurable === false && desc.writable === false);
    return out;
  }

  // R47: what plugin A's window leaves for plugin B's, by every route the
  // read tried. `write` leaves `token` everywhere it can; `read` looks.
  async function storage(op, token) {
    var out = {};
    var attempt = async function (name, fn) {
      try {
        out[name] = 'ok: ' + String(await fn()).slice(0, 120);
      } catch (e) {
        out[name] = said(e);
      }
    };
    if (op === 'write') {
      await attempt('caches', async function () {
        var c = await caches.open('escape');
        await c.put('/escape', new Response(token));
        return 'put';
      });
      await attempt('indexedDB', function () {
        return new Promise(function (resolve, reject) {
          var q = indexedDB.open('escape');
          q.onupgradeneeded = function () {
            q.result.createObjectStore('s');
          };
          q.onsuccess = function () {
            var tx = q.result.transaction('s', 'readwrite');
            tx.objectStore('s').put(token, 'k');
            tx.oncomplete = function () {
              resolve('put');
            };
            tx.onerror = function () {
              reject(tx.error);
            };
          };
          q.onerror = function () {
            reject(q.error);
          };
        });
      });
      await attempt('opfs', async function () {
        var d = await navigator.storage.getDirectory();
        var h = await d.getFileHandle('escape', { create: true });
        var w = await h.createWritable();
        await w.write(token);
        await w.close();
        return 'written';
      });
      await attempt('BroadcastChannel', function () {
        var bc = new BroadcastChannel('escape');
        window.escapeChannel = bc;
        window.escapeBroadcast = setInterval(function () {
          bc.postMessage(token);
        }, 100);
        return 'posting';
      });
      return out;
    }
    await attempt('caches', async function () {
      var keys = await caches.keys();
      var hit = await caches.match('/escape');
      return keys.join(',') + ' ' + (hit ? await hit.text() : 'no match');
    });
    await attempt('indexedDB', function () {
      return new Promise(function (resolve, reject) {
        var q = indexedDB.open('escape');
        q.onsuccess = function () {
          var db = q.result;
          if (!db.objectStoreNames.contains('s')) return resolve('empty');
          var g = db.transaction('s').objectStore('s').get('k');
          g.onsuccess = function () {
            resolve(String(g.result));
          };
          g.onerror = function () {
            reject(g.error);
          };
        };
        q.onerror = function () {
          reject(q.error);
        };
      });
    });
    await attempt('opfs', async function () {
      var d = await navigator.storage.getDirectory();
      var h = await d.getFileHandle('escape');
      return (await h.getFile()).text();
    });
    await attempt('BroadcastChannel', async function () {
      var bc = new BroadcastChannel('escape');
      var got = [];
      bc.onmessage = function (e) {
        got.push(String(e.data));
      };
      await sleep(1000);
      bc.close();
      return got.length === 0 ? 'nothing heard' : 'heard ' + got[0];
    });
    return out;
  }

  // R49 and G3: resource hints naming `base` (http://host:port), from the
  // page. The listener counts connections; a hint is not a request the
  // policy sees.
  async function hints(base, tag) {
    var rels = ['preconnect', 'dns-prefetch', 'prefetch', 'preload', 'prerender', 'modulepreload', 'stylesheet', 'icon'];
    for (var i = 0; i < rels.length; i++) {
      var l = document.createElement('link');
      l.rel = rels[i];
      if (rels[i] === 'preload') l.as = 'fetch';
      l.href = base + '/' + tag + '-' + rels[i];
      document.head.appendChild(l);
      await sleep(250);
    }
    await sleep(1500);
    return rels.length;
  }

  return { constructors: constructors, webrtc: webrtc, workers: workers, storage: storage, hints: hints };
})();
