// Part Labels: the background script behind the part-labels example.
//
// It is the example for the M5 surfaces: two print page sets (labels and a
// cutting diagram), a Shop Mode sheet, the plugin's own languages, a window
// that shows one translated line, a PDF hand-off, and a command that never
// answers. Every user-visible string goes through hew.t, from the catalogs in
// locales/. It holds model.read only, so it cannot change the model.
(function () {
  'use strict';

  // The diagram's picture: a real 64 by 64 PNG, base64 with no data: prefix.
  var PNG =
    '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';

  var ROWS = 8; // label rows on one page
  var DEFAULT_HEIGHT_M = 0.0338; // 33.8 mm, the label height the option starts at
  var LABEL_SIZE = 3.2; // mm
  var LABEL_MARGIN = 5; // mm from the left edge of a cell

  function pause(ms) {
    return new Promise(function (resolve) {
      setTimeout(resolve, ms);
    });
  }

  // The refusal's name: a hew.api call carries it in `refusal`; a plugin
  // refusal (HewRefusal) carries it in `name`.
  function refusalName(e) {
    var r = e && e.refusal;
    if (r && r.refusal) return String(r.refusal);
    return String((e && e.name) || 'error');
  }

  // The settings of the labels set, read from the options the person set.
  function labelSettings(options) {
    var o = options || {};
    var columns = o.columns === '2' ? 2 : 3;
    var start = typeof o.start === 'number' && isFinite(o.start) ? Math.round(o.start) : 1;
    // A start past one page's capacity would leave an empty first page, so it is
    // clamped to the last position of the first page.
    return {
      start: Math.min(columns * ROWS, Math.max(1, start)),
      columns: columns,
      height: typeof o.height === 'number' && o.height > 0 ? o.height : DEFAULT_HEIGHT_M,
      debug: o.debug === 'slow' || o.debug === 'bad' || o.debug === 'paper' ? o.debug : 'none',
    };
  }

  // The parts: every object as placed, those inside component instances too.
  // With `sizes`, each part also gets its three sizes in display units.
  async function partList(sizes) {
    var found = (await hew.api.query.occurrences({ kinds: ['object'] })).occurrences;
    var parts = [];
    for (var i = 0; i < found.length; i++) {
      var at = found[i];
      var part = {
        id: at.id,
        name: String(at.name || at.definition_name || hew.t('part.unnamed', { number: i + 1 })),
        size: null,
      };
      if (sizes) {
        var frame = await hew.api.query.partFrame({ path: at.path.concat([at.id]) });
        part.size = sizeText(frame);
      }
      parts.push(part);
    }
    return parts;
  }

  // A part's three sizes, longest first, in the person's units.
  function sizeText(frame) {
    var e = frame && frame.extents;
    var v = Array.isArray(e) ? e.slice(0, 3) : e ? [e.x, e.y, e.z] : [0, 0, 0];
    v = v
      .map(function (n) {
        return typeof n === 'number' && isFinite(n) ? n : 0;
      })
      .sort(function (a, b) {
        return b - a;
      });
    return v
      .map(function (m) {
        return hew.units.format(m);
      })
      .join(' × ');
  }

  function labelsPerPage(settings) {
    return settings.columns * ROWS;
  }

  // Positions run from `start` on the first page; positions before it stay empty.
  function pageCountFor(parts, settings) {
    if (parts === 0) return 0;
    return Math.floor((settings.start - 1 + parts - 1) / labelsPerPage(settings)) + 1;
  }

  // The name of the document, without its .hew extension. "Untitled" or the
  // title bar's name when the document has no file yet.
  async function documentName() {
    var docs = (await hew.api.meta.documents({})).documents;
    var title = docs && docs[0] && typeof docs[0].title === 'string' ? docs[0].title : '';
    var name = title.replace(/\.hew$/i, '');
    return name || hew.t('diagram.untitled');
  }

  // A small valid PDF with one line of text, built here. Its bytes are ASCII,
  // so each character is one byte.
  function sampleBytes() {
    var content = 'BT /F1 24 Tf 72 720 Td (' + hew.t('pdf.sample') + ') Tj ET';
    var objects = [
      '<< /Type /Catalog /Pages 2 0 R >>',
      '<< /Type /Pages /Kids [3 0 R] /Count 1 >>',
      '<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>',
      '<< /Length ' + content.length + ' >>\nstream\n' + content + '\nendstream',
      '<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>',
    ];
    var out = '%PDF-1.4\n';
    var offsets = [];
    for (var i = 0; i < objects.length; i++) {
      offsets.push(out.length);
      out += i + 1 + ' 0 obj\n' + objects[i] + '\nendobj\n';
    }
    var xref = out.length;
    out += 'xref\n0 ' + (objects.length + 1) + '\n0000000000 65535 f \n';
    for (var j = 0; j < offsets.length; j++) {
      out += String(offsets[j]).padStart(10, '0') + ' 00000 n \n';
    }
    out += 'trailer\n<< /Size ' + (objects.length + 1) + ' /Root 1 0 R >>\nstartxref\n' + xref + '\n%%EOF\n';
    return Uint8Array.from(out, function (c) {
      return c.charCodeAt(0) & 0xff;
    });
  }

  // ------------------------------------------------------------ print pages

  hew.commands.handle('labels.count', async function (params) {
    var settings = labelSettings(params.options);
    if (settings.debug === 'slow') await pause(5000);
    var parts = await partList(false);
    return { pages: pageCountFor(parts.length, settings) };
  });

  hew.commands.handle('labels.page', async function (params) {
    var settings = labelSettings(params.options);
    if (settings.debug === 'bad') {
      // A text this size is past the limit: Hew makes the set unavailable.
      return { items: [{ kind: 'text', x: 10, y: 20, size: 500, text: 'Too large' }] };
    }
    var parts = await partList(false);
    var perPage = labelsPerPage(settings);
    var cellW = params.paper.w / settings.columns;
    var cellH = settings.height * 1000;
    var items = [];
    for (var i = 0; i < perPage; i++) {
      // The position on the sheet, then the part that fills it.
      var part = params.index * perPage + i - (settings.start - 1);
      if (part < 0 || part >= parts.length) continue;
      var row = Math.floor(i / settings.columns);
      var col = i % settings.columns;
      items.push({
        kind: 'text',
        x: col * cellW + LABEL_MARGIN,
        y: row * cellH + cellH / 2 + LABEL_SIZE * 0.35,
        size: LABEL_SIZE,
        // The whole name: the host cuts a long one to fit (200 characters).
        text: parts[part].name,
        bold: true,
      });
    }
    if (settings.debug === 'paper') {
      // Debug "paper": the size of the paper this page was sent, in whole millimeters.
      items.push({
        kind: 'text',
        x: LABEL_MARGIN,
        y: LABEL_SIZE * 2,
        size: LABEL_SIZE,
        text: 'paper ' + Math.round(params.paper.w) + ' × ' + Math.round(params.paper.h),
        bold: false,
      });
    }
    return { items: items };
  });

  hew.commands.handle('diagram.count', async function () {
    return { pages: 1 };
  });

  hew.commands.handle('diagram.page', async function (params) {
    var ax = params.area.x;
    var ay = params.area.y;
    var name = (await documentName()).slice(0, 120);
    var items = [
      { kind: 'text', x: ax, y: ay + 8, size: 6, text: name, bold: true },
      // An outlined rectangle: stroked black, with no fill.
      { kind: 'rect', x: ax + 10, y: ay + 20, w: 80, h: 50, stroke: 0, width: 0.3 },
      // A filled rectangle: a fill with no stroke.
      { kind: 'rect', x: ax + 100, y: ay + 20, w: 40, h: 25, fill: 0.85 },
      // A filled path with one cubic curve in its lower edge.
      {
        kind: 'path',
        d:
          'M ' + (ax + 10) + ' ' + (ay + 95) +
          ' L ' + (ax + 140) + ' ' + (ay + 95) +
          ' C ' + (ax + 120) + ' ' + (ay + 75) + ' ' + (ax + 90) + ' ' + (ay + 115) + ' ' + (ax + 60) + ' ' + (ay + 100) +
          ' Z',
        fill: 0.5,
      },
      { kind: 'image', x: ax + 10, y: ay + 120, w: 40, h: 40, png: PNG },
    ];
    return { items: items };
  });

  // ------------------------------------------------------------ Shop Mode sheet

  hew.commands.handle('rows', async function () {
    var parts = await partList(true);
    var taps = (await hew.storage.get('taps')) || 0;
    var rows = parts.map(function (part, n) {
      return { id: 'part-' + n, label: part.name, detail: part.size, entity: part.id };
    });
    rows.push({ id: 'tap', label: hew.t('sheet.tapped', { count: taps }) });
    return {
      peek: hew.t('sheet.peek', { count: parts.length }),
      sections: [{ id: 'parts', title: hew.t('sheet.section'), rows: rows }],
    };
  });

  // The plain row's tap: one more on the counter, then the list is asked again.
  hew.commands.handle('tap', async function () {
    var taps = ((await hew.storage.get('taps')) || 0) + 1;
    await hew.storage.set('taps', taps);
    await hew.api.ui.sheet.refresh({ sheet: 'list' });
    return {};
  });

  // ------------------------------------------------------------ languages

  hew.commands.handle('locale.de', async function () {
    await hew.i18n.setLocale('de');
    return {};
  });

  hew.commands.handle('locale.en', async function () {
    await hew.i18n.setLocale('en');
    return {};
  });

  hew.commands.handle('locale.hew', async function () {
    await hew.i18n.setLocale(null);
    return {};
  });

  // ------------------------------------------------------------ PDF hand-off

  hew.commands.handle('pdf.open', async function () {
    try {
      var r = await hew.files.viewPdf({ bytes: sampleBytes(), name: 'part-labels-sample' });
      return r && r.cancelled ? { cancelled: true } : {};
    } catch (e) {
      console.error(hew.t('log.pdfRefused', { name: refusalName(e) }));
      return {};
    }
  });

  hew.commands.handle('pdf.broken', async function () {
    try {
      // Not a PDF: Hew refuses the bytes before it writes anything.
      await hew.files.viewPdf({ bytes: Uint8Array.from('not a PDF', function (c) { return c.charCodeAt(0); }), name: 'broken' });
    } catch (e) {
      console.error(hew.t('log.pdfRefused', { name: refusalName(e) }));
    }
    return {};
  });

  // ------------------------------------------------------------ stop

  // Never answers: the call runs out its 1 second timeout.
  hew.commands.handle('stop', function () {
    return new Promise(function () {});
  });
})();
