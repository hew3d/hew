// The cut list window. It shows what the background reads, and asks the
// background for every file, clipboard and packing step; it never touches the
// model itself.
(function () {
  'use strict';

  var rows = [];
  // True while the table shows an imported file rather than the model.
  var imported = false;

  function $(id) {
    return document.getElementById(id);
  }

  function say(text) {
    $('status').textContent = text;
  }

  function refusalText(e) {
    var named = e && e.name && e.name !== 'Error' ? e.name : 'error';
    return named + ': ' + String((e && (e.explanation || e.message)) || e).slice(0, 160);
  }

  function scope() {
    var p = hew.window.params;
    return p && p.scope === 'selection' ? 'selection' : 'all';
  }

  function draw() {
    var body = $('rows');
    var needle = String($('filter').value || '').toLowerCase();
    body.textContent = '';
    var shown = 0;
    rows.forEach(function (r) {
      if (needle && r.name.toLowerCase().indexOf(needle) < 0) return;
      shown++;
      var tr = document.createElement('tr');
      var name = document.createElement('td');
      name.textContent = r.name;
      tr.appendChild(name);
      [r.length, r.width, r.thickness].forEach(function (meters) {
        var cell = document.createElement('td');
        var field = document.createElement('hew-length-field');
        field.setAttribute('readonly', '');
        field.meters = typeof meters === 'number' ? meters : null;
        cell.appendChild(field);
        tr.appendChild(cell);
      });
      body.appendChild(tr);
    });
    $('summary').textContent = shown + ' of ' + rows.length + ' parts';
  }

  async function load() {
    try {
      var r = await hew.background.call('rows', { scope: scope() });
      rows = r.rows;
      imported = false;
      draw();
    } catch (e) {
      say(refusalText(e));
    }
  }

  async function run(name, params, timeout, done) {
    try {
      say('Working...');
      var r = await hew.background.call(name, params, { timeout_ms: timeout });
      done(r);
    } catch (e) {
      say(refusalText(e));
    }
  }

  $('filter').addEventListener('input', draw);

  // The imported table travels with the request, so the file and the
  // clipboard hold what the window shows.
  function withTable(params) {
    if (imported) params.rows = rows;
    return params;
  }

  $('export').addEventListener('click', function () {
    run('exportCsv', withTable({ format: 'csv' }), 120000, function (r) {
      if (r.cancelled) say('Export cancelled.');
      else if (r.saved) say('Saved ' + r.rows + ' parts.');
      else say('Not saved: ' + r.refusal);
    });
  });

  $('import').addEventListener('click', function () {
    run('importCsv', {}, 600000, function (r) {
      if (r.cancelled) return say('Import cancelled.');
      rows = r.rows;
      imported = true;
      draw();
      say('Imported ' + rows.length + ' parts from ' + r.file + '.');
    });
  });

  $('copy').addEventListener('click', function () {
    run('copy', withTable({ scope: scope() }), 120000, function (r) {
      say(r.copied ? 'Copied ' + r.rows + ' parts to the clipboard.' : 'Not copied: ' + r.refusal);
    });
  });

  $('pack').addEventListener('click', function () {
    run('pack', {}, 120000, function (r) {
      if (!r.ok) return say('Not packed: ' + r.error);
      say(
        'Packed ' + r.parts + ' parts into ' + r.sticks + ' sticks of ' + r.stock_m + ' m, best of ' + r.tried + ' orders over ' + r.workers + ' Workers.',
      );
    });
  });

  $('ping').addEventListener('click', function () {
    run('ping', {}, 30000, function (r) {
      say('Alive at ' + Math.round(r.at) + ' ms.');
    });
  });

  hew.background.on('selection', function (data) {
    $('count').textContent = String(data.count);
  });

  hew.window.onParams(function () {
    if (imported) say('Showing the parts of the model.');
    load();
  });

  hew.background
    .call('state', {})
    .then(function (r) {
      $('count').textContent = String(r.selectionEvents);
    })
    .catch(function () {});

  load();
})();
