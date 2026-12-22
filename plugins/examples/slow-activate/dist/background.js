// The slow-activate fixture: the script itself takes two seconds to run, so
// the plugin is still starting for that long. That gap is what the
// queued-action rule (D24) is tested with. The wait counts against the start
// timeout, which is 10 s.
(function () {
  'use strict';

  var end = Date.now() + 2000;
  while (Date.now() < end) { /* hold the start */ }

  var times = 0;
  var waves = 0;

  hew.commands.handle('greet', function () {
    times += 1;
    return { greeting: 'Hello, slowly.', times: times };
  });
  hew.commands.handle('wave', function () {
    waves += 1;
    return { greeting: 'Wave, slowly.', times: waves };
  });
})();
