// The collide-dotted fixture: `tool.run` says it ran.
(function () {
  'use strict';

  hew.commands.handle('tool.run', async function () {
    return { ran: true };
  });
})();
