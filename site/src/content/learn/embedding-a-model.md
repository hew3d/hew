---
title: "Showing a model on a web page"
description: "Put a Hew or SketchUp model on your own website in a 3D view that visitors can turn around, with one folder of files and one HTML tag."
order: 15.2
---

The Hew viewer shows a `.hew` file or a SketchUp `.skp` file on a web page in a 3D view that visitors can orbit, zoom, and click through part by part. It is a folder of files you put on your own site, and one HTML tag. Hew hosts nothing: the viewer and the model are served by your site, and no request goes to hew3d.com.

You need a site that lets you upload files and add a script to a page. A hosted shop or page builder that allows neither can't use the viewer.

**The model file is public.** Anyone who can open the page can download the file named in `src` and open it in Hew. Don't embed a model you aren't willing to give away.

## 1. Get the viewer

Each Hew release has a file named `hew-viewer-vX.Y.Z.zip` on its [release page](https://github.com/hew3d/hew/releases). Download it and unzip it. You get a folder named `hew-viewer`:

| File | What it is |
|---|---|
| `hew-viewer.js` | The viewer. Pages load this one. |
| `hew-viewer.wasm` | The part that reads `.hew` files. The script fetches it from its own folder. |
| `hew-viewer-skp.js`, `hew-viewer-skp.wasm` | The part that reads SketchUp files. The viewer fetches both the first time it is given a SketchUp file, and never on a page that shows only `.hew` files. |
| `example.html` | A page that shows a file named `model.hew` from the same folder. |
| `README.txt` | These instructions in short form. |
| `LICENSE`, `LICENSE-EXCEPTION`, `THIRD-PARTY-NOTICES.txt` | The license texts. They stay with the viewer. |

Keep the nine files together in one folder. The viewer looks for the other three code files beside `hew-viewer.js`.

## 2. Upload it with your model

Upload the whole `hew-viewer` folder to your site, and upload your model. A model saved from Hew with **File ▸ Save** works as it is, and so does a Library item. A `.skp` file from SketchUp 3 through SketchUp 2027 works too.

```
your-site/
  chair.html
  chair.hew
  hew-viewer/
    hew-viewer.js
    hew-viewer.wasm
    hew-viewer-skp.js
    hew-viewer-skp.wasm
    …
```

## 3. Add the tag

Load the script once per page, then put a `<hew-viewer>` tag wherever a model should appear.

```html
<script type="module" src="hew-viewer/hew-viewer.js"></script>

<hew-viewer src="chair.hew"></hew-viewer>
```

The page now shows a panel with a **View in 3D** button. A click loads the model. One page can hold several viewers; they share one copy of the script and of each `.wasm` file.

To try it before touching your own pages, copy a model into the `hew-viewer` folder as `model.hew` and open `example.html` from your site.

## Options

| Attribute | Values | What it does |
|---|---|---|
| `src` | An address | The `.hew` or `.skp` file to show, relative to the page. Leave it out when the page calls [`load()`](#show-a-file-the-page-already-holds). |
| `poster` | An address | A picture shown behind the **View in 3D** button until the model loads. |
| `autoload` | (no value) | Loads the model with the page, without waiting for a click. |
| `view` | `fit`, `saved` | `fit`, the default, opens with the whole model in frame. `saved` opens at the camera the file was saved with; a file with none opens fitted. |
| `units` | `m`, `cm`, `mm`, `arch`, `frac_in`, `dec_in` | The units for part sizes and dimensions. `arch` is feet and inches, `frac_in` is inches with fractions, `dec_in` is decimal inches. |
| `lang` | A language tag | The language of the viewer's buttons and messages. |
| `theme` | `light`, `dark`, `auto` | The viewer's colors. `auto`, the default, follows the visitor's system setting. |

```html
<hew-viewer src="chair.hew" poster="chair.jpg" units="mm" theme="light"></hew-viewer>
```

**Units.** Without `units`, the visitor's region decides, taken from the first language their browser lists: feet and inches in the United States, Liberia, and Myanmar, millimeters in Japan, and meters everywhere else. A browser language that names no region gets meters. The units saved in a SketchUp file are not used.

**Language.** Without `lang`, the viewer uses the language of your page, from its `<html lang="…">`. The viewer ships in English, German, Arabic, Russian, and Japanese. Any other language gets English. The same choice decides whether numbers are written with a decimal point or a decimal comma.

**Changing an attribute later.** `poster`, `units`, `lang`, and `theme` take effect at once. `view` applies the next time a model loads. Changing `src` returns the viewer to its **View in 3D** button, or loads the new file right away when `autoload` is set.

## Show a file the page already holds

A page that has the file in memory, from a file input or a drop, passes it to the element's `load()` method. The file goes nowhere: the viewer reads it in the visitor's browser.

```html
<input type="file" id="pick" accept=".skp,.hew">
<hew-viewer id="preview" units="mm"></hew-viewer>
```

```js
const viewer = document.getElementById('preview');
await customElements.whenDefined('hew-viewer');

document.getElementById('pick').addEventListener('change', async (event) => {
  const result = await viewer.load(event.target.files[0]);
  if (result.state === 'error') console.log(result.error);
});
```

`load()` takes a `File` or other `Blob`, an `ArrayBuffer`, or a typed array. The first four bytes decide whether the file is read as a `.hew` or as a SketchUp file. The name is not looked at.

The promise resolves to an object. It rejects only with a `TypeError`, for an argument of another type.

| Field | Values |
|---|---|
| `state` | `ready`; `empty`, for a file with nothing to draw; `error`; or `superseded`, when a newer `load()`, a `src` change or removal from the page came first, or the element is not on the page. |
| `error` | With `error`: `fetch`, `not-hew`, `newer`, `damaged`, `too-large`, `webgl` or `skp-unsupported`. [When a model doesn't show](#when-a-model-doesnt-show) has the message for each. |
| `format` | With `ready` and `empty`: `hew` or `skp`. |
| `sketchupVersion` | For a SketchUp file, the version that saved it, such as `SketchUp 2019`, when the file says. |

The element has a read-only `state` property: `idle` while it shows its **View in 3D** button, then `loading`, `ready`, `empty` or `error`.

Each change of state fires a `hew-viewer-state` event on the element. The event bubbles, and its `detail` holds `state` and, as in the table, `error`, `format` and `sketchupVersion`. Progress during a load fires nothing. A `src` change fires `idle`. Removal from the page fires nothing.

```js
viewer.addEventListener('hew-viewer-state', (event) => {
  console.log(event.detail.state, event.detail.error);
});
```

- Wait for `customElements.whenDefined('hew-viewer')` before the first call. Until the script has run, the tag has no `load()`.
- Set `view` before the first `load()`. The viewer reads it once, when the first model loads. `units`, `lang` and `theme` can change at any time.
- An element with no `src` still shows its **View in 3D** button until `load()` is called, and a click on that button fails. Call `load()` as soon as the element is on the page, or add the element to the page when there is a file.
- Leave the buffer you passed unchanged until the promise resolves. The viewer reads it in place.
- **Try again** after a failed `load()` reads the same file again.
- A model shown by `load()` is gone when the element leaves the page. Put back, the element shows its button again.

**A `blob:` address in `src`** works only where the page's Content-Security-Policy allows `blob:` in `connect-src`. `load()` needs no such entry. Use `load()` for a file the page holds.

## SketchUp files

The viewer reads `.skp` files from SketchUp 3 through SketchUp 2027 with the importer Hew itself uses, so a model looks as it does when Hew opens it, with its materials, textures, groups and components. Scenes and the import report are not shown.

A big file takes a while. The viewer shows a percentage under the spinner and lets the page respond between steps. The page still stops for a moment when the load begins and again near the end.

The viewer sets no limit on the file's size. A file the browser has no memory for shows "This model is too large to show here.", and the next file loads without a page reload. A page that expects large files can show a picture first and call `load()` when the visitor asks.

A `.skp` in `src` works too. The page then also fetches `hew-viewer.wasm`, which a SketchUp file doesn't use.

## Size on the page

The viewer is as wide as its container and three units high for every four wide. Set a height in your style sheet to change that:

```css
hew-viewer { height: 420px; }
```

Until the script has loaded, the browser doesn't know the tag and gives it no height, so the page jumps when the viewer appears. This rule reserves the space:

```css
hew-viewer:not(:defined) { display: block; aspect-ratio: 4 / 3; }
```

## What visitors can do

| To | Mouse | Touch |
|---|---|---|
| Orbit | Drag with the left or middle button | Drag with one finger |
| Pan | `Shift`+drag, or drag with the right button | Drag with two fingers |
| Zoom | Wheel, toward the cursor | Pinch |
| Select a part | Click | Tap |
| Go inside a group or component | Double-click | Double-tap |

A click on a part shows its name and its three sizes, largest first. **X-ray** makes faces see-through, **Fit** brings the whole model back into frame, and **Back** or `Esc` leaves a group or component. The viewer changes nothing in the file and has no measuring tool.

**The viewer doesn't take over scrolling.** Until a visitor clicks or taps inside the viewer, the wheel and a one-finger swipe scroll your page, and a pinch zooms the page. A tap gives the viewer the focus and selects the part under it. From then on the wheel and a pinch zoom the model and one finger orbits, until the visitor clicks or taps somewhere else on the page.

Inside a component, a part that appears several times lights up in every place at once. If those copies differ in scale, the card shows the size of the first one that is visible.

Guides and section cuts are not drawn, and neither is an open line drawn on a face. A closed shape drawn on a face and never pushed or pulled has already divided that face, so its outline shows as plain edges, without the orange it has in Hew. Dimensions and labels are drawn. Parts hidden in the file, or carrying a hidden tag, stay hidden, and visitors can't show them.

A plain text link reading **Hew**, in the lower right corner, goes to hew3d.com. It can't be turned off.

## What it costs a visitor

Before the click, the page fetches the script, about 200 KB compressed, and the poster if you set one. The first `.hew` file fetches `hew-viewer.wasm`, about 800 KB compressed. That makes about 1 MB for the viewer on a first visit, and the browser's cache after that.

The first SketchUp file fetches `hew-viewer-skp.js`, about 4 KB, and `hew-viewer-skp.wasm`, about 1.5 MB compressed. A page that shows only `.hew` files never fetches those two.

A large `.hew` model freezes the page for a moment while it loads. The viewer sets no size limit on the file.

Go easy on `autoload` when a page holds many viewers. Each loaded viewer keeps its own 3D drawing surface, and browsers allow a page only so many at once before they shut down the oldest. Leave the click in place on such a page so that only the models a visitor asks for are loaded.

## What your site has to do

- Serve the files over `http://` or `https://`. A page opened straight from disk can't load the viewer.
- Serve the file named in `src` from the same site as the page, or send it with a CORS header that lets the page read it.
- If the site sends a Content-Security-Policy, the policy has to allow the viewer. The next section lists what it needs.

The viewer works best when the server sends the two `.wasm` files as `application/wasm`. A server that sends them as `application/octet-stream` still works; for `hew-viewer.wasm` the browser console shows a warning.

### Content-Security-Policy

With every file on the page's own site, this policy is enough:

```
script-src 'self' 'wasm-unsafe-eval'; connect-src 'self'; img-src 'self' blob:
```

| Directive | Has to allow | Without it |
|---|---|---|
| `script-src` | The site that serves `hew-viewer.js` and `hew-viewer-skp.js`, and `'wasm-unsafe-eval'` | The viewer says "This model couldn't be loaded." |
| `connect-src` | The sites that serve the two `.wasm` files and the file named in `src`. A file passed to `load()` needs no entry. | The same message. |
| `img-src` | `blob:`, for the model's textures, and the site that serves the poster if you set one | The model appears with its textures missing, and only the browser console says why. |

`default-src 'self'` does not cover `blob:`, so name it in `img-src`. `style-src` needs nothing in current browsers. The policy was tested in Chromium, with `.hew` and SketchUp files, under `default-src 'none'` with only the three directives above and `style-src 'self'` given to the viewer.

## When a model doesn't show

Every message comes with a **Try again** button.

| Message | Cause |
|---|---|
| This model couldn't be loaded. | The model or one of the viewer's own files didn't arrive: a wrong or missing `src`, a file that isn't there, a network failure, or a policy on the site that blocks it. The browser console has the detail. |
| This isn't a Hew or SketchUp file. | The file is something else. For a `src`, that is often the site's "not found" page. |
| This model needs a newer Hew viewer. | The file uses a file format newer than the viewer on your site reads. Most files saved by a newer Hew still show; this one does not. [Update the viewer](#updating-the-viewer). |
| This file is damaged and can't be shown. | The file is incomplete or corrupt. Upload it again. |
| This SketchUp file can't be shown. Saving it again from SketchUp usually fixes that. | The importer can't read this `.skp`. |
| This model is too large to show here. | The model has more than a million placed parts or nests components more than 64 levels deep, or the browser ran out of memory reading a SketchUp file. |
| 3D isn't available in this browser. | The browser has WebGL turned off, or it shut the 3D view down, which happens on a device short of graphics memory. |

## Updating the viewer

A viewer opens files saved by its own version of Hew or an older one, and from version 1.5.1 it opens most files saved by a newer Hew too. It shows what it understands and leaves out what it doesn't, with no message, so a part made with a newer feature can look different from how it looks in Hew, or be missing a detail.

Update the viewer when a model shows "This model needs a newer Hew viewer.", or when it doesn't look the way it does in Hew. Download the viewer from the release you saved the model with and replace the `hew-viewer` folder on your site. The first lines of `hew-viewer.js` name the version it came from.

## License

The viewer is part of Hew and is free software under the GNU Affero General Public License, version 3. `LICENSE` holds the full text. It covers the four code files: `hew-viewer.js`, `hew-viewer.wasm`, `hew-viewer-skp.js` and `hew-viewer-skp.wasm`. `hew-viewer-skp.wasm` includes Skpwright, the SketchUp file reader, under the GNU General Public License, version 3 only. `THIRD-PARTY-NOTICES.txt` lists Skpwright and the other open-source code built into the four files, with its licenses. Keep those files in the folder with the scripts.

The license covers the viewer, not what sits beside it: showing models with the unmodified viewer places no license requirement on your web page or your models.

The first lines of `hew-viewer.js` give the address of the source code for that exact version. If you change the viewer, the license asks you to publish the source of your changed version and to offer it to the people who use it on your site.
