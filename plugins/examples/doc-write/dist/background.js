// The doc-write fixture's background: the window's button calls `ping` (a
// surface call, answered here) and gets `heard: true` back.
(function () {
  'use strict';

  hew.surfaces.handle('ping', async function () {
    return { heard: true };
  });
})();
