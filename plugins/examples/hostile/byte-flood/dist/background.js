// A test fixture. Sends `count` clipboard writes of `bytes` bytes each. Each is
// a byte message to the host. By default they all go at once, so their bytes
// pass the per-second budget: Hew must stop the plugin and keep drawing. With
// `one_at_a_time`, each waits for its answer first, and the command says how
// many were sent and how many were refused.
(function () {
  'use strict';

  function nameOf(e) {
    return String((e && (e.name || e.explanation || e.message)) || e).slice(0, 120);
  }

  hew.commands.handle('flood', async function (params) {
    var count = (params && params.count) || 400;
    var bytes = (params && params.bytes) || 1048576;
    var text = 'x'.repeat(bytes);
    var sent = 0;
    var refused = 0;
    var first = null;
    var t0 = performance.now();
    function write() {
      return hew.clipboard.writeText(text).then(
        function () {
          sent++;
        },
        function (e) {
          refused++;
          if (first === null) first = nameOf(e);
        },
      );
    }
    if (params && params.one_at_a_time) {
      for (var i = 0; i < count; i++) await write();
    } else {
      var all = [];
      for (var j = 0; j < count; j++) all.push(write());
      await Promise.all(all);
    }
    return { sent: sent, refused: refused, first_refusal: first, wallMs: performance.now() - t0 };
  });
})();
