// A test fixture for save tokens. `issue` asks the person for a place (a
// user act is needed, so it runs from its menu item) and keeps the token,
// which `last` hands out, since a menu item's result goes nowhere. `try` writes
// with the kept token twice (the second is a reuse) and then with a forged
// one, and says what happened in a message. `write` takes a token as a
// parameter: a spec passes a forged one, a used one, or one issued to a second
// copy of this plugin. Every bad token must be refused by the host, and the
// refusal is reported rather than thrown.
(function () {
  'use strict';

  function refusalOf(e) {
    // A refusal from `hew.api` carries its name in `refusal`.
    var r = e && e.refusal;
    if (r && r.refusal) return r.refusal + ': ' + String(r.explanation).slice(0, 160);
    var named = e && e.name && e.name !== 'Error' ? e.name : 'error';
    return named + ': ' + String((e && (e.explanation || e.message)) || e).slice(0, 160);
  }

  var kept = null;

  async function write(token, text) {
    try {
      await hew.files.write(token, text);
      return { saved: true, refusal: null };
    } catch (e) {
      return { saved: false, refusal: refusalOf(e) };
    }
  }

  hew.commands.handle('issue', async function () {
    var target = await hew.files.saveTarget({ suggested_name: 'token-test.csv', formats: ['csv'] });
    if (target.cancelled) return { cancelled: true, token: null, format_id: null };
    kept = target.token;
    return { cancelled: false, token: target.token, format_id: target.format_id };
  });

  hew.commands.handle('last', function () {
    return { token: kept };
  });

  hew.commands.handle('write', function (params) {
    return write(params.token, params.text);
  });

  hew.commands.handle('try', async function () {
    var said = function (r) {
      return r.saved ? 'written' : r.refusal.split(':')[0];
    };
    var first = await write(String(kept), 'first\n');
    var reuse = await write(String(kept), 'reuse\n');
    var forged = await write('not-a-token-hew-gave', 'forged\n');
    var report = 'First ' + said(first) + ', reuse ' + said(reuse) + ', forged ' + said(forged);
    await hew.api.ui.toast({ text: report });
    return { report: report };
  });
})();
