// The loop-safe fixture: `tick` only reads the model. Calling it in a loop
// changes nothing and returns the same count for the same model.
(function () {
  'use strict';

  hew.commands.handle('tick', async function () {
    var found = await hew.api.query.occurrences({ kinds: ['object'] });
    return { objects: found.occurrences.length };
  });
})();
