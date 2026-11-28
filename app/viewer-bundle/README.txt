Hew viewer
==========

The Hew viewer shows a .hew file on a web page in a 3D view that
visitors can orbit, zoom, and click through part by part. You host it
yourself: this folder and your model go on your own site, and nothing
is fetched from hew3d.com.

The full guide is at https://hew3d.com/learn/embedding-a-model/


In this folder
--------------

  hew-viewer.js             the viewer; pages load this file
  hew-viewer.wasm           reads .hew files; the script fetches it
                            from its own folder
  example.html              a page that shows model.hew from this folder
  README.txt                this file
  LICENSE                   the license (GNU AGPL, version 3)
  LICENSE-EXCEPTION         Hew's additional permission for plugins
  THIRD-PARTY-NOTICES.txt   the other open-source code in the viewer


Put a model on a page
---------------------

1. Upload this whole folder, hew-viewer, to your site.

2. Upload your .hew file.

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

Anyone who can open the page can download the .hew file and open it in
Hew. Don't embed a model you aren't willing to give away.


Options
-------

Add any of these to the <hew-viewer> tag.

  src="chair.hew"     The file to show. Required.
  poster="chair.jpg"  A picture shown until the model is loaded.
  autoload            Load the model with the page, without a click.
  view="saved"        Open at the camera saved in the file. The default,
                      "fit", opens with the whole model in frame.
  units="mm"          m, cm, mm, arch (feet and inches), frac_in
                      (fractional inches) or dec_in (decimal inches).
                      Without it the visitor's region decides: feet and
                      inches in the US, Liberia and Myanmar, millimeters
                      in Japan, meters elsewhere.
  lang="de"           The viewer's language: en or de. Without it the
                      page's own language decides. Other languages get
                      English.
  theme="dark"        light, dark or auto. The default, auto, follows
                      the visitor's system setting.

The viewer is as wide as its container, and three units high for every
four wide. Set a height in your style sheet to change that:

  hew-viewer { height: 420px; }

Until the script has loaded, the tag has no height, and the page jumps
when the viewer appears. This rule reserves the space:

  hew-viewer:not(:defined) { display: block; aspect-ratio: 4 / 3; }


What your site has to do
------------------------

- Serve the files over http:// or https://. A page opened straight
  from disk can't load the viewer.

- Serve the .hew file from the same site as the page, or send it with
  a CORS header that lets the page read it.

- If the site sends a Content-Security-Policy, it has to allow four
  things. With every file on the page's own site, this is enough:

    script-src 'self' 'wasm-unsafe-eval';
    connect-src 'self';
    img-src 'self' blob:

  script-src   the site that serves hew-viewer.js, and
               'wasm-unsafe-eval'. Without the second, the viewer
               says "This model couldn't be loaded."
  connect-src  the sites that serve hew-viewer.wasm and the .hew file.
  img-src      blob:, for the model's textures, and the site that
               serves the poster if you set one. Without blob: the
               model appears with its textures missing, and only the
               browser console says why. default-src 'self' does not
               cover blob:.
  style-src    nothing, in current browsers.

  This was tested in Chromium.

A site that doesn't let you upload files and add a script to a page
can't use the viewer.


Good to know
------------

- Before the click, the page fetches only hew-viewer.js (about 200 KB
  compressed) and the poster. The first click fetches hew-viewer.wasm
  (about 510 KB compressed) and the model.

- The viewer doesn't take over scrolling. Until a visitor clicks or
  taps inside it, the wheel and a one-finger swipe scroll your page,
  and a pinch zooms the page. A tap gives the viewer the focus and
  selects the part under it. From then on the wheel and a pinch zoom
  the model and one finger orbits, until the visitor clicks or taps
  elsewhere on the page.

- A large model freezes the page for a moment while it loads.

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
written for Hew. THIRD-PARTY-NOTICES.txt lists the other open-source
code built into hew-viewer.js and hew-viewer.wasm, with its licenses.

The license covers the viewer, not what sits beside it: showing models
with the unmodified viewer places no license requirement on your web
page or your models.

Keep LICENSE, LICENSE-EXCEPTION and THIRD-PARTY-NOTICES.txt in this
folder, beside the script.

The source code for this exact version is at the address in the first
lines of hew-viewer.js. Hew's source is at https://github.com/hew3d/hew

If you change the viewer, the license asks you to publish the source
of your changed version and to offer it to the people who use it on
your site.
