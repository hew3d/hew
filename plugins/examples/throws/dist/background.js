// The throws fixture: `boom` throws an uncaught error; `ok` returns normally.
(function () {
  'use strict';

  hew.commands.handle('boom', async function () {
    throw new Error('boom went off on purpose');
  });

  hew.commands.handle('ok', async function () {
    return { ok: true };
  });
})();
