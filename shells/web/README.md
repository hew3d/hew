# Hew Web Shell

This directory packages the Hew app as a static web deployment. Run `pnpm --dir shells/web build` to produce `shells/web/dist/`, which contains the complete web application ready for deployment.

Deploying your own copy (homelab, private network, anywhere other than
`app.hew3d.com`)? See `docs/SELF_HOSTING.md` — it walks through the same
headers and 404 handling documented below, packaged as a canonical nginx
config at `shells/web/deploy/nginx.conf`.

## Content Security Policy

The build injects a CSP `<meta>` into `dist/index.html` via `inject-csp.mjs`
(the last step of `build`). The policy text is `web.production` in
`shells/csp/policies.json`. It differs from the desktop policy in three
places: it has no Tauri `ipc:` sources, it adds `manifest-src` for the PWA
manifest, and its `connect-src` is `'self' blob: https:` so the Library can
read sources on other hosts (the desktop reads them through Rust and has no
`https:` entry). `frame-ancestors` is absent because a `<meta>` policy
ignores it.

`inject-csp.mjs` reads two build-time variables. `HEW_PREVIEW=1` injects
`web.preview`. `HEW_WEB_SOURCES=off` injects `web.strict`, whose
`connect-src` is `'self' blob:`; the app sees that policy at run time and
turns Library sources off. Setting both is a build error.

The CSP lives here, not in the shared `app/index.html`, on purpose: the web
build copies `app/dist`, so anything in the source `index.html` would also land
in the desktop build and intersect with the Tauri CSP, breaking IPC.

**Deploy note — headers:** a `<meta>` CSP cannot express `frame-ancestors`
(clickjacking protection) or `report-uri`. Where you control the host, also send
an HTTP header, e.g. `Content-Security-Policy: frame-ancestors 'none'` (or
`X-Frame-Options: DENY`). Serving the CSP as a full HTTP header instead of a
`<meta>` is strictly better if the host allows it — the meta is the portable
floor for dumb static hosts.

**Deploy note — no opener policy.** The site handoff
(`app/src/io/siteHandoff.ts`) needs `window.opener`: a listed website
opens the app in a new tab and passes it a file with `postMessage`. A
`Cross-Origin-Opener-Policy` header on the app breaks it, so none of the
header files (`_headers`, `_headers.beta`, `deploy/nginx.conf`) sets one.
The protocol is in `docs/dev/SITE_HANDOFF.md`.

**Hosted copies.** `app.hew3d.com` is the Cloudflare Pages project
`hew-app`, deployed by `release.yml` with `_headers` copied into `dist/`.
The beta copy at `beta.hew3d.com` is a second project, `hew-app-beta`,
deployed by the `deploy-beta` job in `ci.yml`, which copies `_headers.beta`
in its place. That file is the same header set plus `X-Robots-Tag: noindex`,
so the unlinked beta stays out of search. Neither file goes into the
self-hosting tarball.

`scripts/check-production-artifacts.mjs` holds a built `dist/index.html`
to the production policy or the strict one, each pinned to a copy under
`shells/csp/baseline/`.

**Deploy note — no edge-injected scripts.** `script-src` admits `'self'`
only, in the default policy and the strict one. The `https:` in
`connect-src` lets the page read data from other hosts; it does not let a
script from another host run. (The "Open on Phone" relay needs no entry of
its own: it is served from the same origin under `/relay/`, a Workers route
on app.hew3d.com or `hew-relay` behind the self-hoster's own web server; see
workers/share-relay/README.md and docs/SELF_HOSTING.md.) Any tag a CDN or
host injects into the served HTML — an analytics beacon, a RUM agent, a tag
manager — violates the policy. Such a tag
is either blocked (collecting nothing, so the feature is a lie) or executing in
defiance of the policy, and its exceptions reach the page as muted
cross-origin errors with no attribution. Leave host-side script injection
switched off for this origin. Note also that a service worker precaches
`index.html` keyed on the *built* file's revision, so HTML altered at the edge
is cached by installed clients and never invalidated by a redeploy.

## 404 handling

`404.html` ships in `dist/` so the host returns a real 404 for unknown paths.
Without it, SPA-style hosts (Cloudflare Pages among them) answer any missing
path with `index.html` and a `200`, which turns a stale or mistyped
`/assets/*.js` reference into an HTML document that the browser then tries to
parse as JavaScript. The app routes on `window.location.hash`, never on the
path, so nothing depends on a catch-all rewrite.
