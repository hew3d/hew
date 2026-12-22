// The requires-dependent fixture: `ask` returns what the required plugin says.
// The host's command surface is the same as any plugin's; this file only
// makes the requirement visible to a person.
(function () {
  'use strict';

  hew.commands.handle('ask', async function () {
    return { base: 'asked' };
  });
})();
