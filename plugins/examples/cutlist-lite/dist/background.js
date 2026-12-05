// Cut List (lite): the background script behind the cutlist-lite example.
//
// It reads the parts of the open model (model.read) and runs its own window
// (no permission). CSV goes out and comes in through the system dialogs
// (files). Copy puts the table on the clipboard after the person allows the
// clipboard permission, which the plugin asks for on the first Copy and never
// holds at install. It holds no model.write, so it cannot change the model.
//
// The packing job follows wasm-job: one WebAssembly module is compiled once,
// and each nested Worker gets the compiled module, never bytes. The module's
// `count` export is wasm-job's trial-division counter, run here as CPU load so
// that Ping can be seen answering while the job runs. The packing itself,
// first-fit decreasing over several orders of the parts, is plain JavaScript in
// each Worker. No packing kernel is compiled to WebAssembly in this example.
(function () {
  'use strict';

  // The same module as wasm-job's: it exports `count(start, stop, step)`.
  var BYTES = new Uint8Array([
    0, 97, 115, 109, 1, 0, 0, 0, 1, 8, 1, 96, 3, 127, 127, 127, 1, 127, 3, 2, 1, 0, 7, 9, 1, 5, 99, 111, 117, 110, 116, 0, 0, 10, 95, 1, 93, 1,
    4, 127, 32, 0, 33, 3, 2, 64, 3, 64, 32, 3, 32, 1, 79, 13, 1, 32, 3, 65, 2, 79, 33, 6, 65, 2, 33, 4, 2, 64, 3, 64, 32, 6, 69, 13, 1, 32, 4,
    32, 4, 108, 32, 3, 75, 13, 1, 32, 3, 32, 4, 112, 69, 4, 64, 65, 0, 33, 6, 11, 32, 4, 65, 1, 106, 33, 4, 12, 0, 11, 11, 32, 5, 32, 6, 106,
    33, 5, 32, 3, 32, 2, 106, 33, 3, 12, 0, 11, 11, 32, 5, 11,
  ]);

  // A nested Worker: runs first-fit decreasing over the orders it is given,
  // and burns the counter's cycles between them.
  var CHILD = [
    'function sticksFor(parts, stock) {',
    '  var rem = [];',
    '  for (var p = 0; p < parts.length; p++) {',
    '    var placed = false;',
    '    for (var s = 0; s < rem.length; s++) if (rem[s] >= parts[p]) { rem[s] -= parts[p]; placed = true; break; }',
    '    if (!placed) rem.push(stock - parts[p]);',
    '  }',
    '  return rem.length;',
    '}',
    'onmessage = function (e) {',
    '  var d = e.data;',
    '  var i = new WebAssembly.Instance(d.module);',
    '  var t0 = performance.now();',
    '  var best = Infinity;',
    '  var tried = 0;',
    '  for (var s = d.index; s < d.candidates; s += d.workers) {',
    '    var a = d.lengths.slice().sort(function (x, y) { return y - x; });',
    '    var r = s % a.length;',
    '    a = a.slice(r).concat(a.slice(0, r));',
    '    if (s % 2 === 1) a.reverse();',
    '    var n = sticksFor(a, d.stock);',
    '    if (n < best) best = n;',
    '    tried++;',
    '    i.exports.count(0, d.load, 1);',
    '  }',
    '  postMessage({ index: d.index, tried: tried, best: best, ms: performance.now() - t0, isModule: d.module instanceof WebAssembly.Module });',
    '};',
  ].join('\n');

  var compiles = 0;
  var cached = null;
  function compiled() {
    if (cached === null) {
      compiles++;
      cached = WebAssembly.compile(BYTES);
    }
    return cached;
  }

  function clamp(value, min, max, fallback) {
    if (typeof value !== 'number' || !isFinite(value)) return fallback;
    return Math.min(max, Math.max(min, Math.floor(value)));
  }

  // Refusals carry a name; anything else is named by its code and text.
  function refusalOf(e) {
    // A refusal from `hew.api` carries its name in `refusal`.
    var r = e && e.refusal;
    if (r && r.refusal) return r.refusal + ': ' + String(r.explanation).slice(0, 160);
    var named = e && e.name && e.name !== 'Error' ? e.name : 'error';
    return named + ': ' + String((e && (e.explanation || e.message)) || e).slice(0, 160);
  }

  function scopeOf(p) {
    return p && p.scope === 'selection' ? 'selection' : 'all';
  }

  function formatOf(p) {
    return p && p.format === 'csv-plain' ? 'csv-plain' : 'csv';
  }

  // ------------------------------------------------------------ the model

  // A part's three sizes, longest first: its frame's extents in meters.
  function sizesOf(frame) {
    var e = frame && frame.extents;
    var v = Array.isArray(e) ? e.slice(0, 3) : e ? [e.x, e.y, e.z] : [0, 0, 0];
    v = v.map(function (n) {
      return typeof n === 'number' && isFinite(n) ? n : 0;
    });
    return v.sort(function (a, b) {
      return b - a;
    });
  }

  // The parts are the solids as placed: every object, including each one
  // inside a component instance. With the selection scope, a selected group or
  // instance brings in everything under it.
  async function partRows(scope) {
    var only = null;
    if (scope === 'selection') {
      var sel = await hew.api.selection.get({});
      only = {};
      for (var s = 0; s < sel.ids.length; s++) only[sel.ids[s]] = true;
    }
    // Hidden ones too, only to number the unnamed ones as the Outliner does.
    var found = (await hew.api.query.occurrences({ include_hidden: true })).occurrences;
    // A row's container is its group (`parent`), or the instance it is placed
    // through (the end of `path`). Containers come before what they hold.
    var seen = {};
    var key = function (path, id) {
      return path.concat([id]).join('/');
    };
    // How many members of each container have been listed so far: an
    // unnamed object is "Object n", n its place among them, as in the
    // Outliner.
    var members = {};
    var rows = [];
    for (var n = 0; n < found.length; n++) {
      var at = found[n];
      var box = at.parent !== null ? key(at.path, at.parent) : at.path.length > 0 ? key(at.path.slice(0, -1), at.path[at.path.length - 1]) : '';
      members[box] = (members[box] || 0) + 1;
      var held = box === '' ? null : seen[box];
      var here = {
        chosen: only === null || only[at.id] === true || !!(held && held.chosen),
        // An unnamed object inside a component takes the component's name.
        component: at.kind === 'instance' ? at.name || at.definition_name : held && held.component,
      };
      seen[key(at.path, at.id)] = here;
      if (!here.chosen || at.kind !== 'object' || at.hidden) continue;
      var size = sizesOf(await hew.api.query.partFrame({ path: at.path.concat([at.id]) }));
      rows.push({
        id: at.id,
        name: String(at.name || here.component || 'Object ' + members[box]).slice(0, 64),
        length: size[0],
        width: size[1],
        thickness: size[2],
      });
    }
    return rows;
  }

  // ---------------------------------------------------------- CSV and text

  function csvCell(text) {
    var s = String(text);
    // A cell that a spreadsheet would read as a formula gets a leading quote,
    // and so does one that already looks guarded, so that import can take
    // exactly one quote off again.
    if (/^'*[=+\-@]/.test(s)) s = "'" + s;
    if (/[",\r\n]/.test(s)) s = '"' + s.replace(/"/g, '""') + '"';
    return s;
  }

  function unguarded(cell) {
    return /^'+[=+\-@]/.test(cell) ? cell.slice(1) : cell;
  }

  // The least precision a CSV length gets, by format: Hew's own default
  // rounding. A coarser display setting (whole meters, say) would write an
  // 18 mm board as 0 m.
  var CSV_PRECISION = { m: 3, cm: 2, mm: 1, dec_in: 3, frac_in: 16, arch: 16 };

  function csvPrecision() {
    var st = hew.units.state();
    var least = CSV_PRECISION[st.format];
    if (st.precision === 'exact' || least === undefined) return st.precision;
    return typeof st.precision === 'number' ? Math.max(st.precision, least) : least;
  }

  // A length that did not parse on import stays blank.
  function lengthText(meters, format) {
    if (typeof meters !== 'number') return '';
    // Exports use the neutral locale and no "~", at the person's precision
    // or finer; the exact form gives every digit.
    var opts = { plain: true, precision: format === 'csv-plain' ? 'exact' : csvPrecision() };
    return hew.units.format(meters, opts);
  }

  function csvOf(rows, format) {
    var lines = ['name,length,width,thickness'];
    for (var i = 0; i < rows.length; i++) {
      var r = rows[i];
      lines.push(
        [csvCell(r.name), csvCell(lengthText(r.length, format)), csvCell(lengthText(r.width, format)), csvCell(lengthText(r.thickness, format))].join(','),
      );
    }
    return lines.join('\r\n') + '\r\n';
  }

  function tsvOf(rows) {
    var lines = ['Part\tLength\tWidth\tThickness'];
    for (var i = 0; i < rows.length; i++) {
      var r = rows[i];
      lines.push(
        [r.name].concat([r.length, r.width, r.thickness].map(function (m) { return typeof m === 'number' ? hew.units.format(m) : ''; })).join('\t'),
      );
    }
    return lines.join('\n') + '\n';
  }

  // One CSV line, with quoted fields and doubled quotes.
  function parseLine(line) {
    var cells = [];
    var cur = '';
    var quoted = false;
    for (var i = 0; i < line.length; i++) {
      var c = line[i];
      if (quoted) {
        if (c === '"' && line[i + 1] === '"') {
          cur += '"';
          i++;
        } else if (c === '"') quoted = false;
        else cur += c;
      } else if (c === '"') quoted = true;
      else if (c === ',') {
        cells.push(cur);
        cur = '';
      } else cur += c;
    }
    cells.push(cur);
    return cells;
  }

  // ------------------------------------------------------------ the files

  // The window sends its own rows while it shows an imported table, so that
  // Export and Copy give what the person sees. Otherwise the model is read.
  function rowsFrom(given, scope) {
    return Array.isArray(given) ? Promise.resolve(given) : partRows(scope);
  }

  // Ask for the target first, then compute, then write: the target's token
  // lives five minutes, and the person chose the place before the work. Both
  // formats are offered, the asked one first (browsers take the first of the
  // formats that share an extension), and the chosen one decides the content.
  async function exportFile(format, given) {
    var formats = format === 'csv-plain' ? ['csv-plain', 'csv'] : ['csv', 'csv-plain'];
    var target = await hew.files.saveTarget({ suggested_name: 'cut-list.csv', formats: formats });
    if (target.cancelled) return { cancelled: true, saved: false };
    var rows = await rowsFrom(given, 'all');
    try {
      await hew.files.write(target.token, csvOf(rows, target.format_id));
    } catch (e) {
      return { cancelled: false, saved: false, refusal: refusalOf(e) };
    }
    return { cancelled: false, saved: true, format_id: target.format_id, rows: rows.length };
  }

  async function importFile() {
    var picked = await hew.files.open({ formats: ['csv'], multiple: false });
    if (picked.cancelled) return { cancelled: true };
    var text = new TextDecoder().decode(picked.files[0].bytes);
    var lines = text.split(/\r?\n/);
    var rows = [];
    for (var i = 0; i < lines.length; i++) {
      if (lines[i] === '') continue;
      var cells = parseLine(lines[i]);
      if (i === 0 && cells[0].toLowerCase() === 'name') continue;
      rows.push({
        id: null,
        name: unguarded(cells[0]).slice(0, 64),
        length: hew.units.parse(cells[1] || ''),
        width: hew.units.parse(cells[2] || ''),
        thickness: hew.units.parse(cells[3] || ''),
      });
      if (rows.length >= 5000) break;
    }
    return { cancelled: false, rows: rows, file: picked.files[0].name.slice(0, 64) };
  }

  // -------------------------------------------------------------- clipboard

  async function copyTable(scope, given) {
    try {
      // Asked first: Hew allows the question only right after the click, and
      // reading a large model takes longer than that. Names the plugin already
      // holds are granted at once; a no leaves the table where it is.
      await hew.api.permissions.request({ permissions: ['clipboard'], reason: 'To copy the cut list as text.' });
    } catch (e) {
      return { copied: false, refusal: refusalOf(e) };
    }
    var rows = await rowsFrom(given, scope);
    try {
      await hew.clipboard.writeText(tsvOf(rows));
    } catch (e) {
      return { copied: false, refusal: refusalOf(e) };
    }
    return { copied: true, rows: rows.length };
  }

  // ----------------------------------------------------------- the packing

  async function packJob(p) {
    var stockMm = clamp(Math.round((typeof p.stock === 'number' ? p.stock : 2.44) * 1000), 100, 50000, 2440);
    var workers = clamp(p.workers, 1, 16, Math.min(4, navigator.hardwareConcurrency || 1));
    var candidates = clamp(p.candidates, 1, 200000, 2000);
    var load = clamp(p.load, 1, 5000000, 200000);
    var rows = await partRows('all');
    var lengths = [];
    for (var i = 0; i < rows.length; i++) {
      var mm = Math.round(rows[i].length * 1000);
      if (isFinite(mm) && mm > 0) lengths.push(mm);
    }
    if (lengths.length === 0) return { ok: false, error: 'no_parts' };
    var longest = Math.max.apply(null, lengths);
    if (longest > stockMm) return { ok: false, error: 'part_longer_than_stock', longest_m: longest / 1000 };

    var t0 = performance.now();
    var module = await compiled();
    var url = URL.createObjectURL(new Blob([CHILD], { type: 'text/javascript' }));
    var jobs = [];
    for (var w = 0; w < workers; w++) jobs.push(slice(module, url, w, workers, candidates, lengths, stockMm, load));
    var slices = await Promise.all(jobs);
    URL.revokeObjectURL(url);
    var best = Infinity;
    var tried = 0;
    for (var k = 0; k < slices.length; k++) {
      if (slices[k].best < best) best = slices[k].best;
      tried += slices[k].tried;
    }
    return {
      ok: true,
      parts: lengths.length,
      stock_m: stockMm / 1000,
      workers: workers,
      candidates: candidates,
      tried: tried,
      sticks: best,
      wallMs: performance.now() - t0,
      compiles: compiles,
      slices: slices.map(function (s) {
        return { index: s.index, tried: s.tried, best: s.best, ms: s.ms, isModule: s.isModule };
      }),
    };
  }

  function slice(module, url, index, workers, candidates, lengths, stock, load) {
    return new Promise(function (resolve, reject) {
      var w = new Worker(url);
      w.onmessage = function (e) {
        w.terminate();
        resolve(e.data);
      };
      w.onerror = function (e) {
        w.terminate();
        reject(new Error('nested worker failed: ' + e.message));
      };
      w.postMessage({ module: module, index: index, workers: workers, candidates: candidates, lengths: lengths, stock: stock, load: load });
    });
  }

  function ping() {
    return { alive: true, at: performance.now() };
  }

  // ------------------------------------------------------ the selection count

  // Selection events received, kept in storage so a reload keeps the count.
  var seen = 0;
  var loaded = hew.storage.get('selectionEvents').then(function (v) {
    seen = typeof v === 'number' ? v : 0;
  });
  hew.events.on('selection_changed', function () {
    loaded
      .then(function () {
        seen++;
        hew.surfaces.post('main', 'selection', { count: seen });
        return hew.storage.set('selectionEvents', seen);
      })
      .catch(function () {});
  });

  // ------------------------------------------------------------- commands

  hew.commands.handle('parts', async function (params) {
    var rows = await partRows(scopeOf(params));
    return { rows: rows, count: rows.length };
  });
  hew.commands.handle('export', function (params) {
    return exportFile(formatOf(params));
  });
  hew.commands.handle('pack', function (params) {
    return packJob(params || {});
  });
  hew.commands.handle('ping', ping);
  hew.commands.handle('events', function () {
    return { count: seen };
  });

  // ---------------------------------------------------- the window's calls

  hew.surfaces.handle('rows', async function (p) {
    return { rows: await partRows(scopeOf(p)) };
  });
  hew.surfaces.handle('exportCsv', function (p) {
    return exportFile(formatOf(p), p && p.rows);
  });
  hew.surfaces.handle('importCsv', function () {
    return importFile();
  });
  hew.surfaces.handle('copy', function (p) {
    return copyTable(scopeOf(p), p && p.rows);
  });
  hew.surfaces.handle('pack', function (p) {
    return packJob(p || {});
  });
  hew.surfaces.handle('ping', ping);
  hew.surfaces.handle('state', function () {
    return { selectionEvents: seen };
  });
})();
