// A test fixture. Each command makes a call the host must refuse without the
// person's act (`no_user_activation`), or a URL it must refuse on its own
// (`url_scheme_refused` and the rest). Refusals are reported, not thrown, so
// the spec can read every one.
(function () {
  'use strict';

  // Hew refuses these for what they are: the scheme, then the length.
  var BAD = [
    'javascript:alert(1)',
    'data:text/html,<p>x</p>',
    'ftp://example.com/file',
    'file:///etc/passwd',
    'not a url',
    'https://example.com/' + 'a'.repeat(2100),
  ];

  // These are web addresses, so only the missing act refuses them here. After
  // a person's act, Hew shows the whole address before it opens anything.
  var DECEPTIVE = [
    'https://www.paypal.com@evil.example/',
    'https://example.com/a b',
    'https://example.com/\u0007bell',
    'https://example.com/\u202eevil',
  ];

  function refusalOf(e) {
    // A refusal from `hew.api` carries its name in `refusal`.
    var r = e && e.refusal;
    if (r && r.refusal) return r.refusal + ': ' + String(r.explanation).slice(0, 160);
    var named = e && e.name && e.name !== 'Error' ? e.name : 'error';
    return named + ': ' + String((e && (e.explanation || e.message)) || e).slice(0, 160);
  }

  async function open(url) {
    try {
      var r = await hew.api.ui.openUrl({ url: url });
      return { opened: r.opened, refusal: null };
    } catch (e) {
      return { opened: false, refusal: refusalOf(e) };
    }
  }

  hew.commands.handle('open_no_activation', async function () {
    return open('https://example.com/hew');
  });

  hew.commands.handle('open_bad', async function () {
    var all = BAD.concat(DECEPTIVE);
    var results = [];
    for (var i = 0; i < all.length; i++) {
      var r = await open(all[i]);
      results.push({ index: i, opened: r.opened, refusal: r.refusal });
    }
    return { results: results };
  });

  hew.commands.handle('read_no_activation', async function () {
    try {
      var text = await hew.clipboard.readText();
      return { length: text.length, refusal: null };
    } catch (e) {
      return { length: null, refusal: refusalOf(e) };
    }
  });
})();
