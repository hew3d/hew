# Write a plugin

A Hew plugin is a folder with a manifest and one JavaScript file. The manifest says what the plugin is, what it asks permission for, and what it adds to Hew. The script runs in a sandbox and reaches the model through the same command API that `hew-cli` and agents use.

The plugin API is still 0.x. It can change between Hew releases, and the changelog says when it does.

## The smallest plugin

Two files. `hew-plugin.json`:

```json
{
  "manifest": 1,
  "id": "com.example.manifest-only",
  "name": "Manifest Only",
  "version": "0.1.0",
  "description": "A plugin with a manifest and an empty background script, for trying the install flow.",
  "api": 1,
  "main": "dist/background.js",
  "permissions": ["model.read"]
}
```

and an empty `dist/background.js`. It installs, appears in the Library, turns on and off, and uninstalls. It does nothing else, which makes it the right place to start.

## Give it a command

A command is declared in the manifest and answered in the script. Add to the manifest:

```json
"activation": ["on_command"],
"contributes": {
  "commands": [
    {
      "id": "greet",
      "class": "read_only",
      "summary": "Says hello.",
      "params": {
        "type": "object",
        "properties": { "name": { "type": "string", "maxLength": 100 } },
        "additionalProperties": false
      },
      "result": {
        "type": "object",
        "properties": { "greeting": { "type": "string" } },
        "required": ["greeting"],
        "additionalProperties": false
      }
    }
  ]
}
```

and in `dist/background.js`:

```js
hew.commands.handle('greet', async function (params) {
  return { greeting: 'Hello, ' + (params.name || 'world') };
});
```

Hew defines `hew` before your script runs. The command registers as `com.example.manifest-only.greet`. A caller needs `model.read` to run a `read_only` command and `model.write` to run a `mutating` one. Hew checks the params against your schema before your handler sees them, and checks your result on the way out.

A mutating command runs as one undo step: Hew holds the model for your command until it returns, and the person can cancel it. A read-only command that tries to change the model is refused.

Your own script calls Hew's commands through `hew.api`, named as they are in the [API reference](https://github.com/hew3d/hew/blob/main/docs/API_REFERENCE.gen.md) without the leading `hew.`: `hew.api.view.hidden({})` runs `hew.view.hidden`.

The script is one classic script, run in strict mode. Bundle to a plain script or an IIFE; top-level `import` and `export` are refused.

## The manifest

`hew-plugin.json` sits at the package root. It is JSON, UTF-8, with no comments. A key Hew doesn't know is refused, and so is a key Hew knows but does not act on yet.

| Field | Required | What it is |
|---|---|---|
| `manifest` | yes | `1` |
| `id` | yes | Lowercase reverse-DNS, such as `com.example.cutlist`: two or more labels of letters, digits, and hyphens, 128 characters at most. The first label can't be `hew`. |
| `name` | yes | 1 to 64 characters. A string, or an object with one name per language. |
| `version` | yes | Semver 2.0.0 |
| `api` | yes | `1` |
| `main` | yes | The background script, a path inside the package |
| `description` | no | A string, or an object with one description per language |
| `author` | no | `{ "name": "…", "url": "…" }`; `url` is optional |
| `license`, `homepage`, `source` | no | Strings |
| `hew` | no | The Hew versions it runs on, as a semver range: `">=1.6.0"` |
| `icon` | no | An image inside the package: PNG, JPEG, GIF, WebP, or SVG |
| `requires` | no | Other plugins it needs: `[{ "id": "…", "range": "^1.0.0" }]` |
| `permissions` | no | What it can do from the moment it is installed |
| `optionalPermissions` | no | What it may ask for later |
| `activation` | no | When it starts. By default: when one of its commands is called, one of its windows opens, or an event it listens for arrives. `on_startup` starts it with Hew and needs an `activationReason`. |
| `activationReason` | with `on_startup` | Why it starts with Hew. The install sheet shows it. |
| `data` | no | `{ "version": 1 }`, recorded with the install |
| `agent` | no | `{ "notes": "agent-notes.md" }`: the path inside the package of a Markdown file for AI agents that call your commands, 4 KiB at most |
| `locales` | no | Its own translations |
| `contributes` | no | What it adds to Hew |

`contributes` holds `commands`, `actions`, `menus`, `toolbars`, `windows`, `events`, `exportFormats`, `importFormats`, `printPages`, and `sheets` (lists in Shop Mode). An action's icon must be an SVG. The [plugin reference](https://github.com/hew3d/hew/blob/main/docs/agents/PLUGINS.md) defines each.

## Permissions

A plugin gets what its manifest lists under `permissions`, and the person sees each line before they install.

| Permission | It lets the plugin |
|---|---|
| `model.read` | read the model |
| `model.write` | change the model |
| `attributes.write` | store its own data on parts, materials, and the document |
| `view` | read and change the selection, hide and show, move the camera |
| `documents.save` | save, export, and import the open document |
| `documents.discard` | close or revert the open document |
| `documents.other` | open, create, and reach other documents |
| `files` | ask the person to pick a file to open or save |
| `clipboard` | read and write the clipboard |
| `library` | add to and change the Library |

`attributes.write:<namespace>` adds one more namespace the plugin can write attributes under.

Ask for the least that works. An update that asks for more than the version before it is held for review before it reaches the list.

Put a permission you need only sometimes in `optionalPermissions` and ask for it when the person does the thing that needs it:

```js
await hew.api.permissions.request({ permissions: ['view'], reason: 'To show which parts are hidden.' });
```

Hew asks the person, and only right after they used one of your actions or acted in one of your windows. The request is refused in Shop Mode.

There is no network permission. A plugin cannot fetch, post, or open a socket, and a package that lists `network:` is refused. To send someone to a web page, call `hew.api.ui.open_url({ url })`: Hew shows the whole address and the person decides. It takes `http` and `https` addresses only.

## A window

A plugin window is an HTML page from your package, declared under `contributes.windows`:

```json
"windows": [{ "id": "log", "title": "Marker Log", "html": "ui/index.html" }]
```

Open it from the background script with `hew.api.ui.open({ window: 'log' })`, or give an action the command `"ui.open:log"`. The page runs in its own sandbox. It talks to your background script, and the background script talks to Hew:

```js
// In the page:
const rows = await hew.background.call('rows', {});

// In dist/background.js:
hew.surfaces.handle('rows', async function (params) {
  return { rows: [] };
});
```

The page is stricter than a web page:

- No `fetch`, and no remote images, fonts, scripts, or stylesheets. Ship everything in the package.
- No frames. `iframe`, `object`, and `embed` are removed.
- No `<link>` other than a stylesheet, and no `<meta http-equiv>`.
- `document.write` does nothing. Build the page with the DOM.
- No `localStorage`, no cookies, and no Workers. Keep data with `hew.storage` in the background script.
- `setHTML` and `XSLTProcessor` are absent. `innerHTML` works.

When Hew removes a frame, a link, or a `<meta http-equiv>`, or ignores `document.write`, it writes a line to the page's console that says so.

In Chrome, Edge, and other Chromium browsers, and in the Windows app, script in a window can still make the browser contact a host, and Hew cannot stop it. Because of that, every version of a plugin that has a window is read by a maintainer before the Hew plugin list offers it, and the install sheet warns the person. A plugin that does its job with menu items and commands is listed sooner than one with a window.

Windows don't open in Shop Mode. An action that opens one is hidden there.

Make your controls act on `click`. On a touchscreen, the first tap into a window the person isn't using gives your page a `click` and no pointer or touch events, so a control that acts on `pointerdown` or `touchstart` does nothing on that tap. The second tap is a full press.

## Keep data

`hew.storage` in the background script keeps data for the plugin on this device: `get(key)`, `set(key, value)`, `delete(key)`, `list()`, and `onChange(fn)`. `hew.storage.document` has the same five for data that belongs to the open document. Neither is saved in the model file. To store data in the model itself, write attributes, which needs `attributes.write`.

## Test it from a folder

In the desktop app:

1. Turn on **Settings ▸ Plugins ▸ Developer mode**. Hew asks first.
2. In the Library's Plugins side, choose **Install… ▸ Developer folder…** and pick your plugin's folder.
3. Read the sheet and install.

Hew now runs the plugin from the folder. Save a file and the plugin reloads. If a save changes something in the manifest that the person agreed to, such as its permissions, its name, or what it contributes, Hew stops the plugin and shows **Review** on its row; nothing new runs until you allow it. Put the manifest back and the plugin runs again without a review.

From a terminal, `hew-cli plugin dev <folder> --live` asks the running app to show the request to load that folder. You still choose the folder and install in Hew. The command then prints a line when the plugin is installed and each time its version or state changes. Developer mode has to be on first.

The **Console** tab in the plugin's details shows what your background script printed. To read a window page's console, run the plugin in the web app and open the browser's developer tools.

In a browser there is no developer mode. Chrome and Edge have **Install… ▸ From folder…**, which copies the folder in; install again after each change. Firefox and Safari install from a `.hewplugin` file only.

## Package it

A `.hewplugin` file is a zip of the plugin folder's contents, with `hew-plugin.json` at the top level. Anyone can install it with **Install… ▸ From file…**. The install sheet tells them: "Unsigned. Hew cannot tell who made this."

## Get it listed

The Hew plugin list is built from the [`hew3d/catalog`](https://github.com/hew3d/catalog) repository. Publish your plugin as a source, then open a pull request there that adds the source to `plugins.json`. The repository's `PUBLISHING.md` has the format, and its README has the checks. A maintainer reviews each request.

Once listed, every version you publish that passes the checks is recorded with its SHA-256 and, for a git source, its commit. Hew installs that exact package. Three kinds of version wait for a maintainer before people are offered them: one whose name changed, one that can do more than the last one, and every version that has a window.

## Examples

The [`plugins/examples`](https://github.com/hew3d/hew/tree/main/plugins/examples) folder in the Hew repository has working plugins to copy from:

- `manifest-only`: the smallest plugin
- `hello`: one command that counts the objects in the model and remembers how many times it was asked
- `box-writer`: a command that changes the model
- `menus`: menu items, a toolbar, and a window
- `optional-view`: a permission asked for later
- `doc-store`: data kept for the plugin and for the open document
- `event-count`: a plugin that starts when the model changes
- `cutlist-lite`: a parts table in a window, with CSV export and import and the clipboard
- `part-labels`: print pages, a Shop Mode list, and its own translations

The other folders there are test fixtures.

The [plugin reference](https://github.com/hew3d/hew/blob/main/docs/agents/PLUGINS.md) is the full specification.
