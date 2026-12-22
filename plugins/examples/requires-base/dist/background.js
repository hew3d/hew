// The requires-base fixture: one read-only command, `ping`.
(function () {
  'use strict';

  hew.commands.handle('ping', async function () {
    return { base: 'here' };
  });
})();
