# Site handoff

Site handoff lets a website pass one `.skp` or `.hew` file to the Hew web
app in a new tab. The site opens the app, waits for it to say it is ready,
and posts the file's bytes from its tab to Hew's with `postMessage`. No
server sees the file. Hew then asks the person "Open this file?" and opens
it the way it opens a dropped file.

It was written for the Skpwright website, whose converter page holds a
SketchUp file in the visitor's browser and offers an "Open in Hew" button.

The receiving side accepts only `https://skpwright.com`. Hew accepts a file
only from an origin on a fixed list, `SITE_HANDOFF_ORIGINS` in
`app/src/io/siteHandoff.ts`, and that list holds that one origin. Adding a
site takes a release. A tab opened with `?handoff=1` from any other origin
boots as any other tab does, posts nothing, and ignores every message.

The protocol lives in `app/src/io/siteHandoff.ts`. The editor wires it in
`app/src/App.tsx` and Shop Mode in `app/src/shop/ShopApp.tsx`.

## The exchange

1. The site calls `window.open('https://app.hew3d.com/?handoff=1')` from a
   click.
2. Hew boots. When its kernel is up it posts `ready` to `window.opener`.
3. The site posts `file`, with the bytes transferred.
4. Hew posts `received`, then shows its question.
5. When the person has answered and the open has finished, Hew posts
   `result`.

### Open the tab without `noopener`

Hew talks to the site through `window.opener`. A tab opened with
`noopener` or `noreferrer` in the features string has none, and so does a
link with `rel="noopener"` or `rel="noreferrer"`, or a plain
`target="_blank"` link, which browsers treat as `noopener`. Use
`window.open(url)` with no features, and keep the returned window: the
site posts the file to it.

The app cannot be framed, so an iframe is no substitute.

### Messages

Every message is a plain object with `hew: 'handoff'` and `v: 1`.

| From | `type` | Other fields | When |
|---|---|---|---|
| Hew | `ready` | | Once, when the app can take a file |
| Site | `file` | `name: string`, `bytes: ArrayBuffer` | After `ready` |
| Hew | `received` | | When a valid `file` arrives |
| Hew | `result` | `status`: `opened`, `declined`, `failed` or `unsupported` | When the handoff ends |

```js
const hew = window.open('https://app.hew3d.com/?handoff=1');

window.addEventListener('message', (event) => {
  if (event.origin !== 'https://app.hew3d.com' || event.source !== hew) return;
  const message = event.data;
  if (message?.hew !== 'handoff' || message.v !== 1) return;
  if (message.type === 'ready') {
    hew.postMessage(
      { hew: 'handoff', v: 1, type: 'file', name: file.name, bytes },
      'https://app.hew3d.com',
      [bytes],
    );
  }
  // 'received', then 'result' with message.status
});
```

- Hew posts `ready` once for each listed origin, with that origin as the
  target, so only a listed opener can read it. It is never posted again.
  A `file` sent before `ready` is lost: Hew starts listening when it posts
  `ready`.
- The site posts `file` with Hew's origin as the target and the buffer in
  the transfer list. A transferred buffer moves between the tabs without a
  copy, and the site's own reference to it is emptied. Copy the bytes
  first if the page still needs them.
- `received` and `result` go to the origin that sent the file.

The four results:

| `status` | Meaning |
|---|---|
| `opened` | The file is open in Hew. |
| `declined` | The person chose Cancel, or kept their unsaved document when Hew asked about it. |
| `failed` | Hew tried to open the file and could not. Hew showed the reason. |
| `unsupported` | The name ends in something other than `.skp` or `.hew`. Hew showed "Hew cannot open this kind of file." and asked nothing. |

### What Hew accepts

Hew acts on a `file` message only when all of these hold. Anything else
is ignored, with no reply and nothing shown:

- `event.origin` is on the list.
- `event.source` is the tab's `window.opener`.
- `hew` is `'handoff'` and `v` is `1`.
- `bytes` is an `ArrayBuffer` that is not empty.
- `name` is a string of at most 255 characters with something after its
  last `/` or `\`. Hew uses that last part as the file's name.

### Limits and timeouts

- One file per tab. After a valid `file`, or after the wait ends, Hew
  stops listening.
- Hew waits 120 seconds after `ready` for the file. After that the tab is
  an ordinary empty Hew tab.
- A `result` waits on a person and has no time limit.
- The file's kind comes from its name: `.skp` or `.hew`. The other formats
  Hew imports from a drop (`.stl`, `.dae`, `.glb`, `.gltf`, pictures)
  answer `unsupported`.
- Hew sets no size limit on the bytes.
- A reload of the Hew tab before the file opens loses the handoff. The
  parameter is gone from the address by then, so the reload boots
  normally, and the site hears nothing more. A service-worker update can
  cause such a reload.

## What the person sees

The tab opens without the welcome screen and without the offer to recover
unsaved work; a normal tab opened later shows both as usual. When the
file arrives, a dialog asks:

> **Open this file?**
> example.com wants to open Chair.skp (2.0 MB) in Hew.

The first name is the host of the sending origin, port included. Open is
the default button, and Cancel, Escape or a click outside declines. On
Open, Hew takes the path a dropped file takes: it asks about unsaved
changes if there are any, shows the import report for a `.skp`, and saves
afterward as it does for a dropped file.

### Shop Mode

A phone lands in Shop Mode, which receives the file too. It shows its
"Open shared model?" sheet with the sentence "example.com wants to open
Chair.skp." and opens the file read-only. The messages and results are
the same.

### Where it does not run

The desktop app never reads `?handoff=1`. Neither do the `#settings`,
`#library`, `#update` and `#plugin-probe` roots.

## The origin list

`SITE_HANDOFF_ORIGINS` holds exact origins: scheme, host and port, with no
path and no trailing slash. It holds `https://skpwright.com` and nothing
else; the apex only, with no `www`. Production, preview and beta builds
carry the same list. There is no setting for it, so a self-hosted Hew gets
the list its build was made with.

Adding an origin is a one-line edit to that array and takes a Hew
release. `app/src/io/siteHandoff.test.ts` covers the rules above.

For a shipped build, a tab from an origin off the list makes
`siteHandoffRequested()` false. In the editor, the tab removes `handoff`
from its address and boots normally, welcome screen and recovery offer
included.

### The test allowance

A development server and a test build (`import.meta.env.DEV`, or
`VITE_HEW_TEST=1`) also accept a sender at `http://127.0.0.1:<port>` or
`http://localhost:<port>`, and post `ready` with the target `'*'` so a
local sender on any port hears it. In those builds the handoff accepts the
listed origin and the local senders. `scripts/check-production-artifacts.mjs`
fails a shipped bundle that still holds the allowance.

`app/e2e/helpers/handoffSender.ts` is a sender page for tests and for
trying the flow by hand:

```
pnpm --dir app dev
node app/e2e/helpers/handoffSender.ts http://localhost:5173
```

Pass the address the app is served at. The command prints the sender's
address. Its page picks a fixture, opens Hew and logs every message.
`app/e2e/site-handoff.spec.ts` drives the same page. A sender started with
`HANDOFF_SENDER_HOST=::1` is outside the allowance: it sees `ready`,
because a test build posts that to any opener, and never `received` or
`result`.

## Deploying the app

Hew must not send a `Cross-Origin-Opener-Policy` header. That header cuts
the link between the two tabs, and `window.opener` is then null. The
header files under `shells/web/` carry a comment saying so, and
`scripts/check-production-artifacts.mjs` fails on the header.

## What the site should do

- Open the tab from the click itself, so the popup blocker lets it
  through, and keep the returned window.
- Wait up to 90 seconds for `ready`. A first visit downloads the app and
  its kernel before Hew can answer.
- After `received`, wait for `result` with no time limit. The person may
  leave the question open.
- Watch `closed` on the opened window while waiting.
- On a timeout, a closed window or `failed`, offer the file as a download
  with a line telling the person to drop it onto Hew. Treat silence the
  same way: a Hew that does not list the site answers nothing.
- Say in the privacy wording that the button loads app.hew3d.com. The file
  itself still reaches no server.
