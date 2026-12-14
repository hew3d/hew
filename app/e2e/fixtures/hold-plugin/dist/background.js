// A test plugin that holds the document: its commands do not return until the
// button in its window is clicked (or Hew cancels them). For tests and
// playtests only; it is not an example and does not ship.
(function () {
  'use strict';

  // Hew stops a plugin whose command runs 50 seconds, so a hold nobody
  // releases ends by itself a little before that.
  var SELF_RELEASE_MS = 45000;

  // One resolver per command still holding.
  var waiting = [];

  function hold(ctx) {
    return new Promise(function (resolve) {
      var timer = null;
      function done() {
        clearTimeout(timer);
        waiting = waiting.filter(function (w) {
          return w !== done;
        });
        resolve({});
      }
      timer = setTimeout(done, SELF_RELEASE_MS);
      ctx.signal.addEventListener('abort', done);
      waiting.push(done);
    });
  }

  hew.commands.handle('hold', function (params, ctx) {
    return hold(ctx);
  });

  hew.commands.handle('hold_write', async function (params, ctx) {
    await hew.transact(
      [
        { method: 'hew.sketch.draw_rect', as: 'r', params: { plane: { ground: true }, corner_a: [-4, -4, 0], corner_b: [-3, -3, 0] } },
        { method: 'hew.solid.extrude', as: 'e', params: { region: { $ref: 'r#/region_id' }, distance: 1 } },
      ],
      { label: 'Box from Hold Test' },
    );
    return hold(ctx);
  });

  hew.surfaces.handle('release', function () {
    var held = waiting.slice();
    held.forEach(function (done) {
      done();
    });
    return { released: held.length };
  });
})();
