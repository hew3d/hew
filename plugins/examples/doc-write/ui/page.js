// The doc-write fixture's window. The button asks the background for a
// ping and shows the answer. Its click must reach the host even after the
// page has called document.write.
(function () {
  'use strict';

  document.getElementById('ping').addEventListener('click', function () {
    hew.background
      .call('ping', {})
      .then(function (r) {
        document.getElementById('answer').textContent = r.heard ? 'The host heard it.' : 'The host did not hear it.';
      })
      .catch(function () {
        document.getElementById('answer').textContent = 'The call failed.';
      });
  });
})();
