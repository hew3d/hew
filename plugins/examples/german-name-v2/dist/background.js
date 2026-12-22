// The german-name fixture: `name` says the plugin's name. The two versions
// differ only in the German name in the manifest.
(function () {
  'use strict';

  hew.commands.handle('name', async function () {
    return { name: 'Dimension Labels' };
  });
})();
