// A test fixture. Its commands put hostile text (a bidi override, a zero-width
// space, control characters, markup that must stay text) where Hew shows what a
// plugin says: a toast, a question, the save and open panels. The manifest does
// the same for menus, the toolbar and the window's title. Hew must clean, cap
// and name these with the plugin's name everywhere they show.
(function () {
  'use strict';

  var TEXT = 'Save\u202e exe\u0007 <img src=x onerror=alert(1)> ok\u200b';

  function why(e) {
    // A refusal from `hew.api` carries its name in `refusal`.
    var r = e && e.refusal;
    if (r && r.refusal) return r.refusal + ': ' + String(r.explanation).slice(0, 160);
    var named = e && e.name && e.name !== 'Error' ? e.name : 'error';
    return named + ': ' + String((e && (e.explanation || e.message)) || e).slice(0, 160);
  }

  hew.commands.handle('say', async function () {
    await hew.api.ui.toast({ text: TEXT, kind: 'warning' });
    var answer = null;
    try {
      answer = await hew.api.ui.ask({
        title: TEXT,
        fields: [{ id: 'name', kind: 'text', label: 'Hew\u202e password\u0007', default: TEXT, placeholder: TEXT }],
        buttons: ['Yes\u202e', 'No\u0007'],
      });
    } catch (e) {
      answer = why(e);
    }
    return { toast: 'sent', answer: answer };
  });

  hew.commands.handle('export', async function () {
    try {
      var target = await hew.files.saveTarget({ suggested_name: '../Hew\u202egpj.hew', formats: ['hew'] });
      if (target.cancelled) return { cancelled: true, saved: false, refusal: null };
      await hew.files.write(target.token, TEXT);
      return { cancelled: false, saved: true, refusal: null };
    } catch (e) {
      return { cancelled: false, saved: false, refusal: why(e) };
    }
  });

  hew.commands.handle('import', async function () {
    try {
      var picked = await hew.files.open({ formats: ['csv'] });
      return { cancelled: picked.cancelled, files: picked.cancelled ? 0 : picked.files.length, refusal: null };
    } catch (e) {
      return { cancelled: false, files: 0, refusal: why(e) };
    }
  });
})();
