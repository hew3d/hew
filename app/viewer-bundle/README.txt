Hew viewer
==========

The Hew viewer shows a .hew file or a SketchUp .skp file on a web page
in a 3D view that visitors can orbit, zoom, and click through part by
part. You host it yourself: this folder and your model go on your own
site, and nothing is fetched from hew3d.com.

The full guide is at https://hew3d.com/learn/embedding-a-model/


In this folder
--------------

  hew-viewer.js             the viewer; pages load this file
  hew-viewer.wasm           reads .hew files; the script fetches it
                            from its own folder
  hew-viewer-skp.js         starts the SketchUp reader; the viewer
                            fetches it the first time it is given a
                            SketchUp file
  hew-viewer-skp.wasm       reads SketchUp files; fetched together
                            with hew-viewer-skp.js
  example.html              a page that shows model.hew from this folder
  README.txt                this file
  LICENSE                   the license (GNU AGPL, version 3)
  LICENSE-EXCEPTION         Hew's additional permission for plugins
  THIRD-PARTY-NOTICES.txt   the other open-source code in the viewer

Keep all nine files together in one folder. The viewer looks for the
other three code files beside hew-viewer.js.


Put a model on a page
---------------------

1. Upload this whole folder, hew-viewer, to your site.

2. Upload your .hew or .skp file.

3. Add two lines to the page. The first loads the viewer, once per
   page. The second goes wherever the model should appear.

     <script type="module" src="hew-viewer/hew-viewer.js"></script>
     <hew-viewer src="chair.hew"></hew-viewer>

   Both addresses are relative to the page. Change them to match where
   you put the folder and the model.

The page shows a "View in 3D" button, and a click loads the model.

To try the viewer first, copy a model into this folder as model.hew
and open example.html from your site.


The model file is public
------------------------

Anyone who can open the page can download the file named in src and
open it in Hew. Don't embed a model you aren't willing to give away.


Options
-------

Add any of these to the <hew-viewer> tag.

  src="chair.hew"     The file to show, a .hew or a .skp. Leave it out
                      when the page calls load() (next section).
  poster="chair.jpg"  A picture shown until the model is loaded.
  autoload            Load the model with the page, without a click.
  view="saved"        Open at the camera saved in the file. The default,
                      "fit", opens with the whole model in frame.
  units="mm"          m, cm, mm, arch (feet and inches), frac_in
                      (fractional inches) or dec_in (decimal inches).
                      Without it the visitor's region decides: feet and
                      inches in the US, Liberia and Myanmar, millimeters
                      in Japan, meters elsewhere. The units saved in a
                      SketchUp file are not used.
  lang="de"           The viewer's language: en, de, ar, ru or ja.
                      Without it the page's own language decides. Other
                      languages get English.
  theme="dark"        light, dark or auto. The default, auto, follows
                      the visitor's system setting.

The viewer is as wide as its container, and three units high for every
four wide. Set a height in your style sheet to change that:

  hew-viewer { height: 420px; }

Until the script has loaded, the tag has no height, and the page jumps
when the viewer appears. This rule reserves the space:

  hew-viewer:not(:defined) { display: block; aspect-ratio: 4 / 3; }


Show a file the page already holds
----------------------------------

A page that has the file in memory, from a file input or a drop, passes
it to the element's load() method. The file goes nowhere: the viewer
reads it in the visitor's browser.

  <hew-viewer id="preview" units="mm"></hew-viewer>

  const viewer = document.getElementById('preview');
  await customElements.whenDefined('hew-viewer');
  const result = await viewer.load(file);

load() takes a File or other Blob, an ArrayBuffer, or a typed array.
The first four bytes decide whether the file is read as a .hew or as a
SketchUp file. The name is not looked at.

The promise resolves to an object. It rejects only with a TypeError,
for an argument of another type.

  state            "ready"; "empty", for a file with nothing to draw;
                   "error"; or "superseded", when a newer load(), a
                   src change or removal from the page came first, or
                   the element is not on the page
  error            with "error": fetch, not-hew, newer, damaged,
                   too-large, webgl or skp-unsupported
  format           with "ready" and "empty": "hew" or "skp"
  sketchupVersion  for a SketchUp file, the version that saved it,
                   such as "SketchUp 2019", when the file says

The element has a read-only state property: "idle" while it shows its
"View in 3D" button, then "loading", "ready", "empty" or "error".

Each change of state fires a hew-viewer-state event on the element. It
bubbles, and its detail holds state and, as above, error, format and
sketchupVersion. Progress during a load fires nothing. A src change
fires "idle". Removal from the page fires nothing.

  viewer.addEventListener('hew-viewer-state', (event) => {
    console.log(event.detail.state, event.detail.error);
  });

- Wait for customElements.whenDefined('hew-viewer') before the first
  call. Until the script has run, the tag has no load().

- Set view before the first load(). The viewer reads it once, when the
  first model loads. units, lang and theme can change at any time.

- An element with no src still shows its "View in 3D" button until
  load() is called, and a click on that button fails. Call load() as
  soon as the element is on the page, or add the element to the page
  when there is a file.

- Leave the buffer you passed unchanged until the promise resolves.
  The viewer reads it in place.

- "Try again" after a failed load() reads the same file again.

- A model shown by load() is gone when the element leaves the page.
  Put back, the element shows its button again.

- A blob: address in src works only where the page's
  Content-Security-Policy allows blob: in connect-src. load() needs no
  such entry. Use load() for a file the page holds.


SketchUp files
--------------

The viewer reads .skp files from SketchUp 3 through SketchUp 2027 with
the importer Hew itself uses, so a model looks as it does when Hew
opens it, with its materials, textures, groups and components. Scenes
and the import report are not shown.

- A big file takes a while. The viewer shows a percentage under the
  spinner and lets the page respond between steps. The page still
  stops for a moment when the load begins and again near the end.

- The viewer sets no limit on the file's size. A file the browser has
  no memory for shows "This model is too large to show here." The next
  file loads without a page reload. A page that expects large files
  can show a picture first and call load() when the visitor asks.

- A SketchUp file the importer can't read shows "This SketchUp file
  can't be shown. Saving it again from SketchUp usually fixes that."

- A .skp in src works too. The page then also fetches hew-viewer.wasm,
  which a SketchUp file doesn't use.


What your site has to do
------------------------

- Serve the files over http:// or https://. A page opened straight
  from disk can't load the viewer.

- Serve the file named in src from the same site as the page, or send
  it with a CORS header that lets the page read it.

- If the site sends a Content-Security-Policy, it has to allow four
  things. With every file on the page's own site, this is enough:

    script-src 'self' 'wasm-unsafe-eval';
    connect-src 'self';
    img-src 'self' blob:

  script-src   the site that serves hew-viewer.js and
               hew-viewer-skp.js, and 'wasm-unsafe-eval'. Without the
               second, the viewer says "This model couldn't be
               loaded."
  connect-src  the sites that serve the two .wasm files and the file
               named in src. A file passed to load() needs no entry.
  img-src      blob:, for the model's textures, and the site that
               serves the poster if you set one. Without blob: the
               model appears with its textures missing, and only the
               browser console says why. default-src 'self' does not
               cover blob:.
  style-src    nothing, in current browsers.

  This was tested in Chromium, with .hew and SketchUp files, under a
  policy with default-src 'none' that gives the viewer only the three
  lines above and style-src 'self'.

- Send the two .wasm files as application/wasm if the server lets you.
  Sent as another type they still load.

A site that doesn't let you upload files and add a script to a page
can't use the viewer.


Good to know
------------

- Before the click, the page fetches only hew-viewer.js (about 200 KB
  compressed) and the poster. The first .hew file fetches
  hew-viewer.wasm (about 800 KB compressed). The first SketchUp file
  fetches hew-viewer-skp.js (about 4 KB) and hew-viewer-skp.wasm
  (about 1.5 MB compressed). A page that shows only .hew files never
  fetches those two.

- The viewer doesn't take over scrolling. Until a visitor clicks or
  taps inside it, the wheel and a one-finger swipe scroll your page,
  and a pinch zooms the page. A tap gives the viewer the focus and
  selects the part under it. From then on the wheel and a pinch zoom
  the model and one finger orbits, until the visitor clicks or taps
  elsewhere on the page.

- A large .hew model freezes the page for a moment while it loads.

- Go easy on autoload when a page holds many viewers. Each loaded
  viewer keeps its own 3D drawing surface, and browsers allow a page
  only so many at once before they shut down the oldest. Without
  autoload, only the models a visitor clicks are loaded.

- Guides and section cuts are not drawn, and neither is an open line
  drawn on a face. A closed shape drawn on a face and never pushed or
  pulled shows as plain edges on that face. Hidden parts stay hidden.

- A text link reading "Hew" in the lower right corner goes to
  hew3d.com. It can't be turned off.


Versions
--------

A viewer opens files saved by its own version of Hew or an older one.
A file saved by a newer Hew shows "This model needs a newer Hew
viewer." Download the viewer from that Hew release and replace this
folder on your site.

The first lines of hew-viewer.js name the version this folder holds.


License
-------

The viewer is part of Hew and is free software under the GNU Affero
General Public License, version 3. LICENSE holds the full text.
LICENSE-EXCEPTION is an additional permission that covers plugins
written for Hew.

That license notice covers the four code files: hew-viewer.js,
hew-viewer.wasm, hew-viewer-skp.js and hew-viewer-skp.wasm.
hew-viewer-skp.wasm includes Skpwright, the SketchUp file reader,
under the GNU General Public License, version 3 only (GPL-3.0-only).
THIRD-PARTY-NOTICES.txt lists Skpwright and the other open-source code
built into the four files, with its licenses.

The license covers the viewer, not what sits beside it: showing models
with the unmodified viewer places no license requirement on your web
page or your models.

Keep LICENSE, LICENSE-EXCEPTION and THIRD-PARTY-NOTICES.txt in this
folder, beside the scripts.

The source code for this exact version is at the address in the first
lines of hew-viewer.js. Hew's source is at https://github.com/hew3d/hew

If you change the viewer, the license asks you to publish the source
of your changed version and to offer it to the people who use it on
your site.
