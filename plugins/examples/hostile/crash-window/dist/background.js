// A test fixture. The window's button asks for a fatal failure: an error
// nothing catches, thrown from a timer after the call has answered. The realm
// stops, the window shows its stopped overlay, and Hew keeps drawing.
(function () {
  'use strict';

  hew.surfaces.handle('boom', function () {
    setTimeout(function () {
      throw new Error('crash-window: fatal on purpose');
    }, 0);
    return { scheduled: true };
  });
})();
