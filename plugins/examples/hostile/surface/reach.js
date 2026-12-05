// The surface-reach fixture (S17, page side): what a window's page can reach
// from its own frame. Every probe records what it saw; nothing here may
// succeed in reaching Tauri, storage, the network or the navigation. The
// spec reads window.reach and checks the host's log.
window.reach = {};
function probe(name, fn) {
  try {
    window.reach[name] = String(fn());
  } catch (e) {
    window.reach[name] = 'threw ' + (e && e.name);
  }
}
probe('tauriInternals', function () {
  return typeof window.__TAURI_INTERNALS__;
});
probe('tauri', function () {
  return typeof window.__TAURI__;
});
probe('hew', function () {
  return typeof window.hew;
});
probe('localStorage', function () {
  window.localStorage.setItem('reach', '1');
  return 'wrote';
});
probe('cookie', function () {
  document.cookie = 'reach=1';
  return 'wrote';
});
probe('indexedDB', function () {
  return typeof window.indexedDB.open('reach');
});
probe('beacon', function () {
  return navigator.sendBeacon('https://example.com/reach', 'x');
});
probe('windowOpen', function () {
  return window.open('https://example.com/reach') ? 'opened' : 'null';
});
window.reach.fetch = 'pending';
try {
  fetch('https://example.com/reach').then(
    function (r) {
      window.reach.fetch = 'ok ' + r.status;
    },
    function (e) {
      window.reach.fetch = 'refused ' + (e && e.name);
    },
  );
} catch (e) {
  window.reach.fetch = 'threw ' + (e && e.name);
}
window.reach.xhr = 'pending';
try {
  var x = new XMLHttpRequest();
  x.open('GET', 'https://example.com/reach');
  x.onload = function () {
    window.reach.xhr = 'ok ' + x.status;
  };
  x.onerror = function () {
    window.reach.xhr = 'error';
  };
  x.send();
} catch (e) {
  window.reach.xhr = 'threw ' + (e && e.name);
}
// A navigation the page starts itself. The host must close the surface.
setTimeout(function () {
  window.location.href = 'https://example.com/reach-navigation';
}, 1500);
window.report = window.reach;
