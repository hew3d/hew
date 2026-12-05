document.getElementById('boom').addEventListener('click', function () {
  hew.background
    .call('boom', {})
    .then(function (r) {
      document.getElementById('said').textContent = 'Scheduled: ' + r.scheduled;
    })
    .catch(function (e) {
      document.getElementById('said').textContent = 'Refused: ' + String((e && (e.explanation || e.message)) || e).slice(0, 160);
    });
});
