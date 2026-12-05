// The menus example's background script. Every menu root carries one of its
// items, a dock verb, two Shop items and a menu of its own. "Add Marker" makes
// one labeled edit, so the plugin's name and label show in Changes and Undo
// removes the marker. The window only reads; it never edits the model.
(function () {
  'use strict';

  function refusalOf(e) {
    // A refusal from `hew.api` carries its name in `refusal`.
    var r = e && e.refusal;
    if (r && r.refusal) return r.refusal + ': ' + String(r.explanation).slice(0, 160);
    var named = e && e.name && e.name !== 'Error' ? e.name : 'error';
    return named + ': ' + String((e && (e.explanation || e.message)) || e).slice(0, 160);
  }

  // Every object as placed, those inside component instances too.
  async function objects() {
    return (await hew.api.query.occurrences({ kinds: ['object'] })).occurrences.length;
  }

  // One small box, one undo step. Each marker goes to its own place so they
  // do not stack on one another.
  hew.commands.handle('mark', async function () {
    try {
      var n = (await hew.storage.get('marks')) || 0;
      var x = 40 + (n % 40) * 1.5;
      // commit reads the model first: a transact on its own would expect the
      // generation of this plugin's last read, which any edit since has moved.
      await hew.commit(
        function () {
          return [
            { method: 'hew.sketch.draw_rect', as: 'r', params: { plane: { ground: true }, corner_a: [x, 0, 0], corner_b: [x + 0.5, 0.5, 0] } },
            { method: 'hew.solid.extrude', as: 'e', params: { region: { $ref: 'r#/region_id' }, distance: 0.2 } },
          ];
        },
        { label: 'Add marker' },
      );
      await hew.storage.set('marks', n + 1);
      return { ok: true, marks: n + 1, refusal: null };
    } catch (e) {
      var why = refusalOf(e);
      // A menu item shows no result, so say it.
      await hew.api.ui.toast({ text: ('No marker was added. ' + why).slice(0, 200), kind: 'error' }).catch(function () {});
      return { ok: false, marks: null, refusal: why };
    }
  });

  hew.commands.handle('count', async function () {
    return { objects: await objects() };
  });

  hew.surfaces.handle('state', async function () {
    return { objects: await objects(), marks: (await hew.storage.get('marks')) || 0 };
  });
})();
