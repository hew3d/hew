// The marker log's window. It shows counts the background reads; it edits nothing.
(function () {
  'use strict';

  function show() {
    hew.background
      .call('state', {})
      .then(function (r) {
        document.getElementById('objects').textContent = String(r.objects);
        document.getElementById('marks').textContent = String(r.marks);
      })
      .catch(function () {});
  }

  document.getElementById('refresh').addEventListener('click', show);
  show();
})();
