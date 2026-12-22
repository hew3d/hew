// The collide-suffix fixture: `run` says it ran. Its namespaced name collides
// with collide-dotted's `tool.run`.
(function () {
  'use strict';

  hew.commands.handle('run', async function () {
    return { ran: true };
  });
})();
