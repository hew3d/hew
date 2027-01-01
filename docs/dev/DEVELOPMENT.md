# Developing Hew

This guide is for anyone building Hew from source or contributing code. It
covers environment setup, repository layout, the engineering rules every
change is held to, and how work in each part of the stack is expected to
flow.

## 1. Prerequisites & setup

Hew is a Rust workspace (the kernel and its supporting crates) plus a
TypeScript/React application that consumes the kernel through a WASM
binding. Building it end to end needs:

Every toolchain below is pinned to an exact version in a file in this
repository, and CI installs from those same files. §8 covers why that is
non-negotiable and how the pins get bumped.

- **Rust.** The exact toolchain is pinned in `rust-toolchain.toml` (a specific
  release, with the `clippy` and `rustfmt` components and the
  `wasm32-unknown-unknown` target). If you use `rustup`, running any `cargo`
  command from the repository root installs it automatically — so you cannot
  accidentally compile with a different compiler than CI does.
- **`wasm-pack`**, to compile the kernel to WebAssembly. The pinned version
  installs with:
  ```sh
  scripts/install-wasm-pack.sh
  ```
- **Node.js**, at the version in `.node-version`. `fnm` reads that file
  natively, as do GitHub Actions' `setup-node` and Cloudflare Pages. Two
  common managers do not, and will silently leave you on whatever Node your
  shell already had: plain `nvm` only looks for `.nvmrc`, so use
  `nvm use "$(cat .node-version)"`; `asdf` needs `legacy_version_file = yes`
  in `~/.asdfrc` before it will read it.
- **pnpm.** The UI is a pnpm workspace (`app/`, `shells/*`). Its version lives
  in the root `package.json`'s `packageManager` field and pnpm switches itself
  to it, so how you install pnpm in the first place does not matter.
- **Tauri's platform prerequisites**, if you're building the desktop shell
  (a system WebView plus the usual native build tools). See the [Tauri
  prerequisites guide](https://tauri.app/start/prerequisites/) for your OS.

Clone the repository, then:

```sh
scripts/install-wasm-pack.sh     # the pinned wasm-pack
pnpm install                     # install JS/TS dependencies
pnpm --dir app dev               # UI dev server (web build)
pnpm --dir shells/tauri dev      # desktop shell dev
```

The app imports the kernel bindings from `app/src/wasm/pkg`, which is
generated, not checked in. `pnpm --dir app dev` and `pnpm --dir app build`
build it first when it is missing, older than its sources, or the wrong
flavor for the command (`app/scripts/build-wasm.mjs`). The dev server is a
preview build unless `HEW_PREVIEW=0` is set, so it gets the preview kernel;
see [Preview features](#preview-features). The first build compiles the
kernel crates and takes several minutes. The same two commands build the
model viewer's read-only kernel (`crates/wasm-viewer`) twice: the plain
module into `app/src/wasm/pkg-viewer`, and the module with the SketchUp
importer (the crate's `skp` feature) into `app/src/wasm/pkg-viewer-skp`.
Neither has a preview flavor.
`cargo build --workspace` builds every crate natively and is not needed to
run the app.

While you work, run the tests for what you touched. One lane of
`scripts/verify.sh` (`rust`, `web`, `tauri`, `wasm`, `gate`, `wall`)
counts as such a test. The `rust` lane takes a part as a second argument
(`workspace`, `skp`, `kernel`, `preview`, `plugin-host`) and then runs
only that part; the pipeline runs the five as separate jobs. The `skp`
part holds the SketchUp export tests and the viewer's SketchUp loader.

Before a change merges, run the quick check once, on the change's branch:

```
scripts/verify.sh --changed
```

It compares the branch with `main` and runs formatting, lints, the
catalog check and the tests the change reaches. Run it from `main` and it
finds nothing to check.

The pipeline is the full gate. It runs the checks in `scripts/verify.sh`,
the replay corpus, the whole browser suite and the cross-platform
determinism checks. Each job runs on its own runner, so a run takes as
long as its longest chain of jobs: the kernel build, then one shard of the
browser suite. `scripts/verify.sh` with no lane and
`scripts/verify-full.sh` run most of that locally in one sitting;
`verify-full.sh` runs a smoke set of browser specs unless given
`--full-e2e`. `scripts/ci-local.sh` runs the pipeline's own Linux jobs in
containers on a Linux machine (see "The pipeline on a Linux machine"
below). Nothing requires any of the three. Run one when you want the whole
answer before the pipeline gives it.

If a check fails, find out why before running it again. Rerun the one
failing test once to tell a flake from a defect, and report a flake by
name. Do not rerun the whole check hoping for green.

With no lane, `scripts/verify.sh` covers Rust formatting and Clippy (with warnings denied), the whole Rust test suite, a WASM build of the kernel (without `wasm-opt`; CI builds the size-optimized module that ships), the app's type-check/test/build steps, and the Tauri host crate's fmt/clippy. It also builds the model viewer's bundle for other websites and checks which files it holds, without judging their sizes: the kernel in that build is unoptimized. CI's `wasm-release` job and the release workflow run `pnpm --dir app build:viewer` on the optimized module, and that command fails when `hew-viewer.wasm` passes 900 KB gzipped, `hew-viewer.js` passes 450 KB, `hew-viewer-skp.wasm` passes 1700 KB or `hew-viewer-skp.js` passes 60 KB. A workspace run uses default features, so the Rust lane also runs Clippy and the tests of `-p wasm-viewer --features skp`; nothing else compiles the viewer's SketchUp loader. It is deliberately dependency-light and fast, so it does **not** run the browser- and runner-heavy CI lanes — the replay gate and the Playwright E2E suite. A green `verify.sh` is therefore necessary but not sufficient for a green CI run.

`scripts/verify.sh --changed` (or `scripts/verify-changed.sh [base]`) compares the working tree with the merge base on `main` (or the branch you name) and runs the checks for what differs: Clippy and tests for the changed crates and the crates that depend on them, the app's type-check, lint and the unit tests related to the changed files, a handful of smoke specs plus any spec you edited (the visual goldens aside), and so on. An edit to one small crate or one app file takes a minute or two; a kernel edit still rebuilds and tests every crate downstream of it. It skips whatever the change does not touch; the pipeline runs the rest. The header of `scripts/verify-changed.sh` lists what each kind of change runs and what is left to the gate.

The fullest local run is `scripts/verify-full.sh`:

```sh
scripts/verify-full.sh
```

It runs `verify.sh`, the dependency advisories, the golden state-hash
replay gate, the relay contract, and the chromium E2E **smoke set** in both
builds: the specs listed in `scripts/e2e-smoke-specs.txt`, the Preview wall
spec, and every spec file the branch changed.

The whole chromium suite is CI's job. It is serial by design and takes well
over an hour on one machine; CI spreads it over thirteen runners and blocks the
merge on it. The maintainer may run it locally when they want the whole
answer before the pipeline gives it, which is worth the wait for a wide
change (the input pipeline, the tool state machines, the test harness, a
Playwright bump). Agents run it only when asked:

```sh
scripts/verify-full.sh --full-e2e
```

A green run predicts a green CI run with two documented exceptions. The
specs outside the smoke set run only in CI, unless `--full-e2e` is given.
And the **visual-goldens lane blocks in CI but cannot run here**, because its
PNGs are rasterized by the SwiftShader inside CI's pinned Chromium and
false-fail on any other host. If you touched the render path — or bumped
three.js or Playwright — CI has the last word. The gate also skips the
non-blocking webkit run (nightly in CI) and the Desktop E2E workflow
(tauri-driver cannot drive the macOS WKWebView). The header of
`scripts/verify-full.sh` carries the full rationale.

### The pipeline on a Linux machine

`scripts/ci-local.sh` runs the pipeline's Linux jobs for one commit and
says whether that commit would land:

```sh
scripts/ci-local.sh            # HEAD
scripts/ci-local.sh 3b870bd5   # any commit
```

It tests a shallow clone of the commit, never the working tree. Each job
runs in its own container from the image in `scripts/ci/Containerfile`,
and calls the same script the workflow calls, `scripts/ci/jobs/<job>.sh`.
`scripts/ci/jobs.tsv` lists the jobs, what each needs and how many CPUs it
gets; `scripts/ci/check-workflows.py` fails when that file and the
workflows disagree. The run covers every Linux gate job, the visual
goldens included, and the advisory jobs (the audits and Desktop E2E),
which never change the verdict. It needs podman, bash 5, git, `flock` and
python3 with PyYAML.

The output is one line per job instance (`pass`, `fail`, or `not run` with
the reason), the tests that passed only on a retry, the image, gate and
total times, the load at the start and the end, and one verdict line:
`would land`, `would land, unverified: ...` or `would not land: ...`. Logs
and reports go under `~/.local/state/hew/ci-local/`.

The macOS half of the determinism check runs on a Mac over ssh when
`HEW_CI_MAC` names one, in the environment or in
`~/.config/hew/ci-local.env`. Without it that instance is `not run` and
the verdict lists it as unverified. The Windows half always prints
`not run (no Windows machine)`.

A default run takes every thread of the machine. Jobs start when their
CPUs fit in a budget equal to the thread count, in the order of the
manifest. On a 24-thread machine with nothing else building and warm
build caches, a run took about 75 minutes for the gate jobs and 86
minutes in total. A run from empty caches has not been measured. On a
machine that is building other things it takes much longer, and the run
says so at the start. An
instance that runs for 120 minutes is stopped and reported
`fail (timeout)`: that is a limit on hangs, and on a busy machine it does
not mean a check failed.

| Option | Effect |
|---|---|
| `--job <id>` | Run one job or one instance, such as `rust` or `'e2e-chromium-preview[3]'`, and what it needs. Repeatable. Prints no verdict. |
| `--list` | Print every instance with its class, platform and CPUs. |
| `--budget N` | Use N CPUs in place of the thread count. |
| `--like-runner` | Imitate the hosted runners: four instances at once, 4 CPUs each. `--jobs N` changes four to 1 through 6. |
| `--no-mac`, `--no-advisory` | Skip the Mac instance, or the advisory jobs. |
| `--prune` | Delete the build-cache volumes and kept workspaces. |

Only the maintainer starts a run; agents run it when asked. A failed
instance keeps its workspace, and its path is printed.

### Worktrees

A new worktree starts from the main checkout's finished builds, so its
first build compiles only what differs between the two. Set that up once
per machine, on Linux or macOS:

```sh
scripts/setup-warm-builds.sh
```

From then on `git worktree add` clones the main checkout's build folders
by itself, through a post-checkout git hook, and a nightly job runs
`scripts/warm-builds.sh` in the main checkout as it stands: the job moves
no branch and changes no source file. It runs at 05:00; `--at HH:MM`
changes the time, and `--remove` undoes the setup. A refused clone never
stops the worktree from being made. The hook prints the reason, and the
clone can be run by hand later, before the worktree's first build:

```sh
cd ../hew-thing
scripts/clone-builds.py
```

`scripts/clone-builds.py` clones every cargo build folder of the main
checkout; `--from <checkout>` names another one. The clones are
copy-on-write: they are made at once and take no space until files
change. That needs XFS with reflink, Btrfs or APFS, and both checkouts on
one volume. Anywhere else the script says so and changes nothing. It also
refuses while the checkout it clones from is building, when the worktree
already has a build folder, and when a build folder it would clone is a
symbolic link.

`scripts/warm-builds.sh` fills the build folders of the checkout you clone
from. It compiles, without running, what the pre-merge check compiles for
a kernel change. The nightly job covers the main checkout; run the script
by hand after a checkout moves to a new commit and the clone is wanted
before the next night. A first warm build, one with no `target/debug` or
no `target/preview/debug` yet, needs 170 GB free, and a later one 50 GB.
With less the script does nothing. `HEW_WARM_MIN_FREE_GB` overrides
either number.

A cloned test program was compiled in the other checkout, which sets one
rule for tests: read `CARGO_MANIFEST_DIR` and `CARGO_BIN_EXE_*` with
`std::env::var_os` when the test runs, never with `env!`. A path compiled
in with `env!` points into the other worktree, and the test would read or
write files there. Compile-time includes such as `include_str!` are fine.
`scripts/ci/tests/test_clone_builds.py` enforces the rule. One
consequence: a test program run directly, not through cargo, needs
`CARGO_MANIFEST_DIR` set.

Cargo records which files each crate was built from. The script points
those records at the new worktree, so an edit there to a file outside a
crate, such as a fixture or the refusal ledger, is noticed.

The clone leaves out the crates that stamp the version derived from git
(`api`, `hew`, `hew-cli`, `hew-relay`) in every profile but debug, so a
release build recompiles them with the worktree's own stamp. A debug build
made with cargo alone, the tests among them, reads no version from git and
reports the crate's own, so a commit does not recompile it. A desktop
build made through `pnpm --dir shells/tauri dev` or `build` is given the
derived version by the wrapper, in debug too, and a commit recompiles
those crates.

## 2. Repository layout

```
crates/kernel/        half-edge mesh, Objects, sticky-geometry rules,
                      watertightness tracking, booleans, undo, serialization
crates/inference/     snapping/inference engine (pure geometry queries)
crates/tessellate/    kernel topology -> render buffers
crates/mesh-heal/     healing passes for imported foreign meshes
crates/dae-import/    COLLADA .dae -> Objects/Instances
crates/gltf-import/   glTF -> Objects/Instances
crates/skp-import/    SketchUp .skp -> Objects/Instances, built on the
                      clean-room Skpwright reader (see rule 7)
crates/stl-import/    STL (binary + ASCII) -> Objects; hand-written parser,
                      no external STL dependency
crates/image-import/  PNG/JPEG -> a placed picture (one painted face in a
                      component, the .skp image shape); reads only the size
crates/hlr/           hidden-line removal: visible line work of a view as 2D
                      segments (+ SVG), for vector Line-art printing and export
crates/headless-render/ the renderers behind hew.view.snapshot and
                      hew.view.line_drawing, shared by hew-cli and the app's
                      live host (over softrender and hlr)
crates/pdfwrite/      hand-written PDF 1.4 writer for Save PDF… and the
                      headless hew.print.pdf
crates/wasm-api/      wasm-bindgen surface exposing the kernel to the UI
crates/wasm-viewer/   the model viewer's wasm-bindgen surface: a second,
                      read-only build of the kernel that loads a .hew
                      file, tessellates, picks and reports part sizes,
                      for the Library's View in 3D and the <hew-viewer>
                      bundle; its `skp` feature builds the module that
                      also loads SketchUp files (hew-viewer-skp.wasm)
crates/hew-relay/     self-hostable "Open on Phone" relay binary (axum;
                      speaks workers/share-relay's contract)
crates/library/       the Hew Library's on-disk layout (folder resolution,
                      item naming, atomic list/read/write/remove), shared
                      by hew-cli's hew.library.* and the desktop shell
crates/sources/       Library sources: the hew.json index and catalog.json
                      formats, source references, request URLs, the
                      public-host check; pure (no I/O, clock or network),
                      used by hew-cli natively and by the app through
                      crates/wasm-api/src/sources_api.rs
crates/plugin-manifest/ the plugin manifest (hew-plugin.json) parser and
                      validator; pure, shared by every host and crates/api
crates/vendor/        vendored third-party code (dae-parser)
app/                  TypeScript UI (viewport, tools, panels, E2E suite)
shells/tauri/         desktop shell
shells/web/           static web build + deploy/ (nginx, relay stanza,
                      systemd unit — shipped inside the release tarball)
workers/share-relay/  the public relay Worker, its unit suite, and the
                      black-box conformance suite both relays must pass
workers/bug-intake/   the private Help ▸ Report Bug intake Worker (chunked
                      upload, Access-protected admin page) and its unit suite
tools/                replay runner and development tooling
corpus/curves/        the curves scoreboard: test models as API scripts and
                      the checked-in result table (section 7)
corpus/determinism/   the determinism golden: hash table, case list, extra
                      models (section 7)
site/                 the hew3d.com website (Astro)
docs/                 architecture, file format spec, roadmap, this guide
scripts/              verify.sh (the pipeline's checks, runnable locally),
                      verify-changed.sh (the check to run before a change
                      merges), verify-full.sh (the fullest local run),
                      ci-local.sh (the pipeline's Linux jobs in containers),
                      ci/ (the job scripts, the job manifest and its
                      checker, the runner image),
                      check-catalogs.sh (message catalogs in sync),
                      relay-contract.sh (relay conformance, both servers)
brand/                logo, mark, and icon assets
```

**Interop crates** all follow the same shape — parse a foreign format into
Hew's Objects/Instances, then hand off to the kernel:

- `dae-import` reads COLLADA 1.4 (`.dae`), the format every SketchUp version
  can export to, via a vendored `dae-parser`.
- `gltf-import` reads glTF 2.0 (`.gltf`/`.glb`).
- `skp-import` reads SketchUp's native `.skp` format directly, using
  [Skpwright](https://github.com/hew3d/skpwright) (crates.io: `skpwright`), a
  clean-room implementation with no SketchUp SDK in its history (rule 7).
- `stl-import` reads STL (binary and ASCII, auto-detected), the format the
  maker community lives in. Hand-written on `std` — no external STL crate —
  since the binary layout is a fixed-width record and the ASCII grammar is a
  handful of whitespace-separated tokens. STL carries no units, so the
  crate is unit-blind (the caller resolves a `unit_scale`); its stored
  facet normals are unreliable and are ignored, same as every other
  importer's foreign normals.
- `image-import` places a PNG or JPEG as a picture, in the shape a `.skp`
  image arrives in: one face painted with the picture inside a component
  named after the file. It reads only the picture's size from its header
  (plus a JPEG's EXIF orientation); the bytes are kept as they are.

A STEP/IGES path is planned as an out-of-process OpenCASCADE converter
(a Tauri sidecar rather than a linked crate, because OpenCASCADE is a
heavyweight C++ dependency the kernel has no business depending on); see
`docs/agents/ROADMAP.md`.

The native `.hew` file format is an open, documented container (a zip
holding a JSON manifest and binary geometry buffers). Its spec lives in
`docs/dev/HEW_FILE_FORMAT.md` and any serialization change must update that spec
in the same commit. The format grows by named features, not by raising a
version number: a file saved with a new feature still opens in every
release from 1.5.1 on, which keeps the data it cannot read and writes it
back. Rule 8 in section 3 has the procedure, and `crates/release-gate`
checks on every verify run that the previous release still reads what
`main` writes.

A release tagged on `main` is proven by a green pipeline run on the
release commit: push it to `ready`, wait for it to land, then push the
tag. A tag cut from a release or integration branch does not pass through
`ready`; run `scripts/verify-full.sh` on that branch before tagging.

**The website** (`site/`) is built by Cloudflare Pages from the `site-live`
branch, not from `main`, so hew3d.com describes the release people can
download while `main` carries the Learn pages for features that have not
shipped yet. Docs for a feature still land on `main` in the feature's own
commit; nothing changes about how you write them. `site-live` is a pointer,
never a branch anyone commits to: the release workflow moves it to each
`vX.Y.Z` tag, and only forward, judged by the version in
`site/src/data/releases.json`, so an out-of-order or re-run release never
rewinds it. A `vX.Y.Z-pre.LABEL` pre-release tag (a build of an effort
that has not shipped, cut from that effort's integration branch) builds
every package but never moves it. The job runs from the workflow file at the tagged commit, so a
patch tag cut from an older release branch moves the pointer only if that
branch carries the job. With Pages' default preview setting, a push to `main`
only produces a preview deployment at `https://main.<pages-project>.pages.dev`
(the project name is in the Cloudflare dashboard), which is the user guide for
the next release and the place to proofread it. A push to `ready` produces a
preview deployment the same way unless preview branches are restricted in the
Pages project. A site fix that cannot wait
for the next release goes to `main` first, then onto the branch from a
throwaway worktree based on the remote tip, never on a stale local branch:

```sh
git fetch origin
git worktree add -B site-live ../hew-site-fix origin/site-live
# cherry-pick the fix, then a plain push; a rejected push means a stale base
```

The next release moves the pointer to its tag, so the fix must be in that
tag's history: if the release is cut from a release branch rather than
`main`, cherry-pick the fix there too.

The maintainer lands work by pushing it to the `ready` branch:

```
git fetch origin
git push origin main:ready
```

The pipeline runs on `ready`. When every gate job is green, its `land` job
fast-forwards `main` to the same commit and `deploy-beta` publishes it. A
red run leaves `main` where it was. Desktop E2E and the dependency audit
run on the same push and report on the commit; they do not hold the
landing.

`land` only fast-forwards. If `main` has commits the push lacks, it fails
and says so: fetch, rebase onto `origin/main`, and push `ready` again.
After amending a pushed commit, force-push `ready`; a run for the replaced
commit lands nothing. Only the maintainer moves `ready`.

A push straight to `main` still runs the pipeline and the deploy, after
the fact. A batch that edits files under `.github/workflows/` is expected
to be refused at the landing step, because the pipeline's own token cannot
publish workflow changes. When `land` reports that, push the batch to
`main` directly.

To see a landed commit's pipeline result, look it up by commit. Its run
is on `ready`, so a list filtered to `main` does not show it.

**The beta web app** (beta.hew3d.com) is a second Cloudflare Pages project,
`hew-app-beta`, separate from the release app at app.hew3d.com. The
`deploy-beta` job in `.github/workflows/ci.yml` deploys it on a direct push
to `main`, and on a push to `ready` once `land` has moved `main`, after the
fourteen gate jobs (`wasm`, `future-fixtures`, `rust`, `release-gate`,
`web`, `tauri`, `replay`, `e2e-chromium-preview`,
`e2e-chromium-production`, `e2e-wall`, `e2e-visual`, `relay-contract`,
`bug-intake-tests`, `wasm-release`) are green. Builds that deploy there set `HEW_BETA_SHA`, which switches on the in-app beta cues and
the "Hew Beta" PWA name. Releases, local builds, E2E builds and the
self-hosting tarball never set it. It does not change the version: the
beta carries the derived version described below, with no `+beta` suffix.

**A build that is not made from a tag derives its version from git.** With
no `HEW_RELEASE_VERSION` set, a build `N` commits after release tag
`vX.Y.Z` reports `X.(Y+1).0-dev.N.g<sha>` (`1.6.0-dev.29.gf21768dd`). A
preview build takes the higher of that and
`X.Y.Z-pre.L.dev.N.g<sha>`, counted from the nearest `vX.Y.Z-pre.L` tag
(`1.6.0-pre.4.dev.1.gf21768dd`). A build exactly on a tag reports the
tag's version, with one exception: a preview build takes the higher of its two
candidates, so one on a release tag that has a newer pre-release tag beneath
it reports that pre-release line's version. Uncommitted changes do not alter it. `hew-cli --version`,
`hew-relay`, the desktop shell, the web UI and the hello's `app.version`
in native builds carry the derived version. Saved files, mesh exports and
the wasm kernel's hello keep the version in the source tree. So does the
whole build when nothing can be derived: git is missing, the clone is
shallow, or the tree is not a checkout of this repository. A cargo build
in a debug profile with neither `HEW_RELEASE_VERSION` nor
`HEW_DERIVED_VERSION` exported does not ask git either: the tests and a
plain `cargo build -p hew-cli` report the crate's own version, so that a
commit does not recompile `api` and everything above it. Release-profile
builds derive. The desktop wrapper (`pnpm --dir shells/tauri dev` and
`build`, `build --debug` included) and the pipeline derive the version
themselves and export it, so their builds carry it in debug too.
`HEW_RELEASE_VERSION` overrides the derived version everywhere, so leave
it unset outside a release build. A leftover `HEW_DERIVED_VERSION` also
wins, silently, so unset it too. The Rust build scripts derive through
`crates/build-version` and the web build through
`scripts/dev-version.mjs`; `node scripts/dev-version.mjs [--preview]`
prints the version. The beta deploy and the Windows nightly run that
command and fail when it derives nothing; the nightly no longer adds a
`-nightly.<run>` suffix. The two Workers
that serve same-origin routes, share-relay and bug-intake, carry
`beta.hew3d.com` routes in their `wrangler.toml`; redeploy each with
`npx wrangler deploy` whenever those routes change. The beta is deliberately
unlinked from the website and the README, so do not add links to it there.

## 3. The rules

These are non-negotiable. They are cited from code comments as
"DEVELOPMENT.md rule *N*" — the numbering is load-bearing; do not renumber
this list.

### The Guiding Light

**An action a person takes in Hew succeeds.** They chose it from what
they could see, so they expect it to work. A refusal after the attempt
reads as a bug in Hew, and it is one: a defect in the code, the logic or
the design. The Guiding Light governs design and implementation alike. A
design or a change that departs from it needs proof that it cannot
comply in that specific case. A strong reason is not enough.

For every action a person can take in the app, Hew does the first of
these that is possible:

1. **Succeed as asked.**
2. **Succeed by adapting.** The kernel may shift, merge, split or rebuild
   geometry so that the action works. The person is directing the action,
   so the adaptation is part of it and is not silent: the preview shows
   the result, and the commit produces what the preview showed. Adapting
   changes the object. It never changes what the person asked for.
3. **Prevent it, visibly, before the attempt.** Where no valid result
   exists, the app shows the blocked state in red while the person hovers
   or drags, with a few words beside the cursor that say why. A blocked
   state blocks the click: nothing commits and no toast follows. The
   verdict comes from the kernel, never from a heuristic in the tool.
4. **Refuse, with a justified exception.** See "Exceptions" below.

**A valid result is a watertight solid.** Every solid Hew creates is
watertight, and nothing in the Guiding Light trades that away. No path
commits a result the validator rejects (rule 2).

**The making tolerance is 0.01 mm** (`tol::MAKING`). A difference smaller
than that does not exist as far as a person is concerned: nobody can
measure it in wood, and precision milling holds about 0.025 mm.

- An adaptation smaller than the making tolerance needs no display.
- A gap, sliver, overlap or misalignment smaller than the making
  tolerance is never grounds for a refusal or a blocked state. The kernel
  absorbs it.
- An adaptation larger than the making tolerance appears in the preview,
  in the command's result and in the log.
- Repeated actions must not add up small adaptations into a change a
  person could measure.

The kernel still computes more finely than the making tolerance. The
making tolerance limits what may be refused. It does not limit how
precisely geometry is compared.

**A blocked state that hides a limit is still a defect.** "No valid
result exists" means none exists even after adapting. "Hew cannot build
it yet" is a limit. A limit may be shown as blocked until it is fixed,
and it stays an open defect in the ledger.

**Scope.** The Guiding Light covers people using the app: pointer,
keyboard, menus and typed values.

- A menu item that cannot work is disabled and says why.
- A typed value that cannot work turns red before Enter.
- A click that silently does nothing is a refusal.
- API, CLI and plugin callers receive typed refusals as before. The app
  reads its verdicts from them.
- A failure whose cause is outside the model and the action (a damaged
  file, a full disk, the network) is reported in plain words. It is not
  a refusal under this rule.
- A dialog that offers the person a way forward is not a refusal.

**Exceptions.** There are two, and only two.

- *A slow verdict.* A tool starts asking the kernel when the person
  begins to hover or drag. If the verdict has not returned at the moment
  of the click, the click commits. If the kernel then refuses, the app
  shows the place in the viewport and the cause. A tool that did not ask
  cannot claim this exception.
- *A justified refusal.* Any other refusal a person can reach needs
  proof: a saved case that reproduces it, the adaptation that was tried
  and where it fails, a measured reason prevention cannot work, and the
  maintainer's written approval. None exists yet.

**The refusal ledger.** `corpus/refusals/LEDGER.tsv` lists every refusal
name with its class, and `corpus/refusals/BUDGET.tsv` holds the number of
refusals in each class. `scripts/verify.sh` fails when a refusal has no
row and when a count differs from its budget.

- Refusals that existed when this rule was adopted are grandfathered:
  they keep working, and each is listed as an open defect until it is
  fixed.
- Fixing a refusal lowers an open count, and the budget is lowered in
  the same change.
- Every other change to the budget is the maintainer's decision. That
  includes a new refusal a person can reach, and moving a refusal into a
  class that is not open.

| class | meaning | open defect |
|---|---|---|
| `unreviewed` | Not yet classified | yes |
| `unbuilt` | A valid result exists, or would if the object adapted, and Hew does not build it yet. Showing it as blocked does not change the class | yes |
| `late` | No valid result exists even after adapting, and the person learns after the attempt, or not at all | yes |
| `justified` | Approved by the maintainer with proof | yes |
| `prevented` | No valid result exists even after adapting, and every surface blocks it from a kernel verdict before the click, or disables the control and says why | no |
| `internal` | Signals a kernel bug. Reaching one is a bug to fix | no |
| `environment` | The cause is outside the model and the action | no |
| `api-only` | No person using the app can reach it | no |

The ledger's `unbuilt` is not the curves scoreboard's `limit`. The
scoreboard grades whether a refusal's message names its cause. The
ledger grades whether the refusal should exist.

1. **Kernel purity.** `crates/kernel`, `crates/inference`, and
   `crates/tessellate` never depend on UI, rendering, filesystem, or network
   crates. The WASM boundary lives only in `crates/wasm-api` and
   `crates/wasm-viewer`.
2. **Invariant checking.** Every public kernel mutation runs the topology
   validator in debug builds (manifold edges, closed face loops, consistent
   watertightness flags, no orphan half-edges). A new mutation ships with
   validator coverage for whatever invariant it establishes, in the same
   change.
3. **Property-based tests.** Geometric operations are backed by
   property-based tests (via `proptest`), not just examples. At minimum:
   extruding a closed profile is watertight; push/pull followed by its
   inverse restores the prior topology; splitting a face and re-merging it
   is the identity operation.
4. **No silent geometry repair.** What Hew does on its own, it does not
   repair silently. Reading a file, importing, healing on import,
   replaying history, updating from the Library and migrating either
   leave geometry as they found it, report every change they made, or
   fail with a typed error. That holds even when a person started the
   work, as with Open and Import, because Hew decides its details. This
   rule does not limit a directed action: one where a person chooses a
   specific change to specific geometry and sees the result before or as
   it commits. There the Guiding Light applies, and the kernel adapts
   geometry so the action succeeds. A code comment that cites this rule
   as the reason a directed action refuses predates this wording and
   carries no authority. The boolean tidy is an adaptation of this kind:
   it merges pieces of a boolean's own cut narrower than
   `tol::FEATURE_MIN` (0.1 µm), moves no point farther than
   `tol::TIDY_REACH` (0.2 µm), and returns what it merged in its result
   and in the log. Those bounds are what the code does today. They are
   not limits set by this rule.
5. **Tests pass before merge.** No change lands with a failing test or a
   Clippy warning. A failing test is never weakened or deleted to make it
   pass without an explicit, reviewed decision to do so.
6. **Units and precision.** All kernel lengths are `f64` meters. Tolerances
   are named constants in `kernel::tol` — inline epsilon literals are not
   permitted anywhere geometry is compared.
7. **Licensing wall.** Nothing derived from the SketchUp SDK — headers,
   constants, or format knowledge obtained under Trimble's license — enters
   this repository or any part of its dependency chain. That admissibility
   test is the rule, full stop. [Skpwright](https://github.com/hew3d/skpwright)
   (crates.io: `skpwright`), the reader behind `crates/skp-import`, is
   derived solely from self-authored test corpora, their own COLLADA
   exports, and public documentation of the MFC `CArchive` serialization
   convention — no SketchUp SDK anywhere in its history. It passes this
   test and is the only sanctioned way `.skp` support exists in this
   project. Anything SDK-derived stays out, permanently, in any project
   Hew depends on.
8. **Discuss before.** Adding a new dependency to a kernel crate, changing
   the native file format, changing the public `wasm-api` surface, or any
   refactor that crosses crate boundaries is proposed and discussed (an
   issue or a PR description laying out the change) before it lands — never
   landed silently inside an unrelated change.

   A file format change that adds data follows this procedure once it is
   agreed:

   1. Add an entry to the kernel's feature registry (`FEATURES` in
      `crates/kernel/src/carry.rs`) with the feature's name, its `since`
      release, its rule (`keep`, `tied` or `readonly`) and its claims. The
      rule is what every older release will do with the data, so choose it
      for them: `keep` for data that stays true whatever happens to its
      owner, `tied` for data an edit to the owner makes wrong, `readonly`
      only when an edit by a build that ignores the data would corrupt
      the model.
   2. Follow the authoring rules in `HEW_FILE_FORMAT.md` §2, Container 34:
      refer to other entities by `sid`, write new keys after the baseline
      keys in ascending order, write new zip entries and new guide or
      annotation kinds after the baseline ones.
   3. Extend the fuzz ops in `document_fuzz` and `session_fuzz` so the
      carry oracle sets, clears and round-trips the new data.
   4. Update `HEW_FILE_FORMAT.md` in the same commit. A test fails when a
      registry entry is not named there.
   5. Leave `MANIFEST_FORMAT_VERSION`, `GEOMETRY_FORMAT_VERSION` and
      `MANIFEST_MAX_READ` alone. Raising `MANIFEST_MAX_READ` stops every
      earlier release from opening the files that need it. Do it only for
      a change no feature can express, and add the new number to
      `crates/release-gate/container-breaks.txt` in the same change, or
      the gate fails.
9. **History replay is guard-exempt, with proof.** A recorded inverse
   (undo) or recorded forward op (redo) re-enters a state the kernel
   already accepted, so the best-effort obstruction heuristics that forward
   operations run are skipped on replay; instead, the replayed result is
   verified against a geometric fingerprint of the recorded state (face
   rings, hole rings, planes) and committed only on a match — after which
   the committed result is ALIGNED to the recorded coordinates, so replay
   restores the accepted state exactly and floating-point noise cannot
   accumulate across undo/redo cycles (see ARCHITECTURE.md §5.7). A
   mismatch fails typed with the object untouched — undo may fail typed on
   a kernel bug, but it is never refused by a heuristic and it never
   corrupts. Structural validation is never skipped on replay. A heuristic
   that can refuse a replay, or a test harness arm that tolerates a failing
   undo, is a bug — not something to whitelist.

## 4. Kernel development

Kernel work is spec-first. The contract for an operation is written before
its implementation: a doc comment describing behavior, typed error cases,
tolerance obligations, and transactionality, paired with tests in
`crates/kernel/tests/op_specs.rs`. Implementing an operation means making an
existing, already-reviewed contract true — not designing one on the fly.

**The workflow for implementing an operation:**

1. Read the operation's doc comment as its contract.
2. Find its (initially `#[ignore]`d) tests in `op_specs.rs`. Un-ignore them
   in the same change that implements the operation — they are the
   acceptance criteria, not an afterthought.
3. Implement. The doc comment and the specs are fixed points: if one seems
   wrong, that's a discussion to have (rule 8), not something to route
   around by editing the spec to fit the code.
4. End every public mutation with the debug-build invariant validator. If
   the operation establishes an invariant the validator doesn't check yet,
   extend the validator in the same change (rule 2).
5. Before committing:
   ```sh
   cargo test --workspace
   cargo clippy --workspace --all-targets -- -D warnings
   cargo fmt --check
   ```

**Standing guarantees, and why they're worth the cost:**

- **Strong exception guarantee.** On `Err`, a mutating operation leaves its
  Object exactly as it was before the call. The straightforward
  implementation — clone, mutate the clone, validate, then swap — is
  correct by construction; only optimize it with a benchmark in hand, never
  by weakening the guarantee.
- **Tolerances are named constants.** Only the constants in `kernel::tol`.
  Never compare floats with `==` for geometric meaning, and never call
  `.normalized().unwrap()` on a vector that might be degenerate — treat
  that case as a typed error.
- **No silent repair** (rule 4) applies to automatic work: reading a
  file, import, heal on import, replay. Inside an operation a person
  directed, adapt the geometry as the Guiding Light describes, and return
  the typed error only when no valid result exists.
- **Handles are generational.** Deleting and re-creating an element changes
  its id; a stale handle simply fails to look anything up rather than
  aliasing something else. Reports can return now-dead handles in their
  `removed_*` fields — that's safe by construction. Never cache a handle
  across a mutation from inside another operation's own implementation.

**Traps worth knowing before you hit them:**

- Outer loops wind counter-clockwise seen from the face normal; a twin pair
  is the same undirected edge traversed in opposite directions
  (`twin.origin == origin(next(h))`).
- Moving geometry invalidates any `Plane` derived from it. Refit planes from
  the boundary (Newell's method) rather than translating a stored plane's
  offset by hand, and remember to refit the *neighboring* faces whose
  boundaries moved too.
- Never transform a normal with the same matrix used for points; normals
  need the inverse-transpose, which is why planes cross transforms through
  a dedicated helper rather than the generic point/vector transform.
- Faces with inner loops are annuli, not disks — the naive Euler formula
  (`V − E + F = 2`) does not hold for them. Use the Euler–Poincaré form that
  accounts for hole loops before assuming a face/edge count is wrong.
- Floating-point round-trips are not bitwise identical
  (`(p + d) − d ≠ p` in general); topology-identity tests compare via
  tolerance-aware equivalence, not exact equality, and new tests should
  hold to the same standard.
- Two faces can each be planar within tolerance against their *own* fitted
  plane and still fail to merge — coplanarity for a merge should be judged
  against one plane refit over the union of both boundaries.

When something doesn't add up — a spec test looks wrong, you need a new
tolerance constant or a public API change, the validator fails and you
don't know why, or you're tempted to mark a test `#[ignore]` or loosen an
assertion "temporarily" — stop and raise it (rule 8) rather than improvise.
A kernel that is honestly incomplete is worth more than one that is
quietly wrong.

## 5. The WASM boundary

`crates/wasm-api` and `crates/wasm-viewer` are the only places the kernel
is exposed to the outside world (rule 1). `wasm-api` is the app's boundary,
and its public surface changes only with the discussion rule 8 requires.
`wasm-viewer` is the model viewer's: a read-only `Scene` with the load,
render, pick, structure and part-size methods the viewer calls, under the
same names and shapes as `wasm-api`, plus `member_part_frame_json`. It has
no recording, replay, sessions, undo or exporters. Its `skp` feature, off
by default, adds `skp-import` and a stepped SketchUp load
(`load_skp_begin`, `load_skp_step`, `load_skp_cancel` in `src/skp.rs`);
the module built with it ships in the `<hew-viewer>` bundle as
`hew-viewer-skp.wasm`. Run its tests with `cargo test -p wasm-viewer
--features skp`. A method
body there converts types and nothing else; logic both crates need lives
in `kernel`, `inference` or `tessellate`, and a parity test in
`crates/wasm-viewer/tests/` compares the two `Scene`s over the fixture
corpus. The boundary follows a small set of conventions; extend
it by matching them, not by inventing new ones per method.

- **State lives inside the module.** The kernel's `Document` is the
  authoritative model. The WASM-side `Scene` is a thin shim over it, adding
  only what the kernel itself may not depend on — the inference engine and
  a per-Object record of where each face sits in its render mesh (the
  render buffers themselves are the app's to keep: on a large model they
  are hundreds of megabytes the kernel's memory cannot spare twice). Every
  mutation goes: call into `Document`, then reconcile those caches from
  what changed. Geometry does not cross the boundary on every frame, only
  on commit.
- **Handles are opaque `u64`s** (JS `BigInt`), reusing the kernel's
  generational slotmap keys. JavaScript stores and passes them back but
  never does arithmetic on them. A stale handle raises a typed error, never
  a crash.
- **Errors are thrown as `JsError`s shaped `CODE: message`.** The code is
  the kernel's typed error variant name, so callers can switch on it
  without parsing prose.
- **Buffers are copied out, never aliased.** Getters return fresh typed
  arrays (`Float32Array`, `Uint32Array`, …); zero-copy views into WASM
  memory are rejected as a category, because memory growth silently
  invalidates them. Expensive results (tessellation) are cached on the Rust
  side and invalidated on mutation, so the copy is cheap in the common case
  of repeated reads with no change in between.
- **Reports are dedicated binding classes** with getter methods, mapping
  1:1 onto the kernel's own report structs — no ad hoc JSON blobs.

**Adding to the surface safely:** write the new method's contract the same
way a kernel operation gets one — inputs, error cases, what it mutates —
and get it discussed before merging (rule 8). Prefer exposing the smallest
read-only accessor that solves the problem over a broad, speculative one;
prefer routing a new capability through an existing report/reconcile path
over adding a bespoke side channel. The people who need the full method
list can read `crates/wasm-api/src/lib.rs` directly; this document is about
the shape new additions should take, not an API reference.

## 6. UI development

The TypeScript app drives the kernel through the WASM boundary; the tool
layer is where user gestures become kernel calls.

**Core principle: the kernel owns truth, tools own gestures.** A tool
accumulates pointer state (a rubber-band rectangle, a preview extrusion
height) entirely as viewport ephemera, and commits it via a single `Scene`
call only when the gesture completes. Nothing partial — a half-drawn
polyline, an unconfirmed push/pull — ever reaches the kernel.

**Tool architecture:**

```ts
interface Tool {
  onPointerMove(snap: Snap | null, ray: Ray): void   // update preview/cues
  onPointerDown(snap: Snap | null, ray: Ray): void    // advance the gesture
  onKey(ev: KeyboardEvent): void                      // esc cancels a stage
  cancel(): void                                      // full reset
  readonly name: string
}
```

A `ToolController` holds exactly one active `Tool` and routes pointer/key
events to it; switching tools cancels the outgoing one first. Camera
navigation (orbit/pan/zoom) is deliberately *not* a tool — it is always
live, bound to its own input (middle-drag, scroll), and never competes with
whatever tool is active.

- **Every pointer move is resolved through the inference/snap query**
  first; a tool only falls back to intersecting a plane itself when
  inference has nothing to offer. Some tools additionally supply a snap
  constraint (an axis lock, or a plane restricted to the face being drawn
  on) that the viewport feeds into the next snap query — features are
  opt-in and detected structurally rather than through a shared base class.
- **Commit, then re-pull.** After a `Scene` mutation, the app re-reads
  whatever geometry the mutation's report says changed (mesh, sketch
  lines, regions) and refreshes the affected UI (watertight badge, undo
  button state). There is no optimistic local geometry — the render always
  reflects what the kernel actually holds.
- **Typed kernel errors surface as toasts**, keyed off the error's `CODE:`
  prefix. Because mutations carry the kernel's strong exception guarantee
  (), handling an error is just clearing the tool's preview state — there
  is never partial state to unwind.
  A toast for a refusal is the fallback. Under the Guiding Light each one
  is an open defect listed in `corpus/refusals/LEDGER.tsv`. A new tool
  shows the blocked state before the click.

**UI text is localized.** Every string a person reads goes through a
Lingui macro (`t`, `<Trans>`, `msg`) and into the gettext catalogs under
`app/src/locales/`; `pnpm --dir app i18n:extract` regenerates them and the
verify gate fails if they are stale. A shipped locale may lag: untranslated
messages show in English and the gate only reports the coverage.
`pnpm --dir app lint` (Oxlint with the Lingui plugin) rejects an unwrapped
string. Numbers a person reads go through `app/src/i18n/format.ts`, never
`toFixed`. Strings in `crates/` stay English: the kernel speaks in typed
error codes and structured history kinds, and the app owns the words.
`docs/LOCALIZATION.md` is the full contract, for contributors and
translators both.

**Testing the UI:** component-level behavior is covered with component
tests (Vitest + Testing Library) alongside the components they exercise.
For behavior that spans the kernel, inference, and the tool layer together,
the app exposes a semantic test harness, `window.__hew_test`, in debug/test
builds only. It lets a driver (a Playwright test, or a console) issue
actions in terms of what a user is doing — draw a rectangle, push/pull a
face, undo, set the camera — and read back state (object counts, selection,
a canonical state hash) without touching the canvas at pixel level. Handles
and other 64-bit values cross this boundary as decimal strings rather than
`bigint`, because `bigint` isn't structured-cloneable out of a browser
automation context and plain numbers lose precision above 2^53; the
harness converts internally. Driving tests through this harness rather than
synthesized pointer events keeps them fast and immune to layout/pixel
flakiness, reserving raw pointer-driven tests for the cases that
specifically need to validate screen-to-world picking.

## 7. Testing & verification

Hew's test suite is a pyramid, deliberately weighted toward its fastest,
most deterministic layers:

| Layer | What it covers | Where |
|---|---|---|
| Rust unit + spec tests | Kernel operation contracts (`op_specs.rs`) | `crates/kernel`, `crates/inference` |
| Property-based tests | Geometric invariants across random inputs | same crates, via `proptest` |
| Component tests | UI component behavior in isolation | `app/`, via Vitest + Testing Library |
| Headless replay | Command-stream replay against a golden state hash, no browser GPU required | `crates/wasm-api` (Node target) |
| End-to-end | Full browser/webview smoke flows, driven mostly through `__hew_test` | `app/` E2E suite (Playwright) |

Most interaction-logic regression coverage belongs in the middle layers —
kernel property tests and headless replay — because they're fast and
immune to rendering flakiness. End-to-end tests stay few and high-value:
smoke-level flows that validate real wiring (rendering, input, the desktop
shell), not exhaustive feature coverage.

`scripts/verify.sh` is what the pipeline runs:

```
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
HEW_PREVIEW=1 cargo clippy / cargo test   (the crates the flag changes)
scripts/wasm-flavors.sh build production web --no-opt; ... build preview web --no-opt
cargo clippy / cargo test -p wasm-viewer --features skp
scripts/wasm-flavors.sh build-viewer --no-opt
scripts/wasm-flavors.sh build-viewer-skp --no-opt
pnpm --dir app typecheck && pnpm --dir app test (both builds) && pnpm --dir app build
vite build -c vite.viewer.config.ts && vite build -c vite.viewer-skp.config.ts
node app/scripts/check-viewer-bundle.mjs --no-budgets
pnpm --dir site check && pnpm --dir site build
```

It also holds the desktop shell crate to the same formatting/Clippy bar,
even though it isn't a workspace member (it carries desktop-only
dependencies that don't belong in the kernel test loop). Every step the
Preview flag changes runs twice, once per build (see below).

### Preview features

Unfinished features live on `main` behind a build-time flag. A preview
build has them; a production build, the one regular users get, has no way
to reach them: no tool, menu item, palette entry, keyboard shortcut, dock
chip or API command. The flag is fixed when Hew is built, so there is
nothing to switch on in a production build.

**The flag.** `HEW_PREVIEW=1` in the build environment makes a preview
build. Any other value, or none, makes a production build. It reaches:

- `crates/api` (its `build.rs` sets `cfg(hew_preview)`), and through it
  `hew-cli`, the MCP server and the WASM module's live API;
- `crates/wasm-api` and `crates/hew-cli`, each with a `build.rs` of its
  own that sets the same cfg, so an export or a subcommand of a feature
  that loads code can be left out of a production build. Each crate fails
  to compile if its flag and the API crate's disagree;
- the desktop shell (`shells/tauri/src-tauri/build.rs`), for the native
  menu and the updater: a preview build never updates itself;
- the app, as `__HEW_PREVIEW__` (`app/vite.config.ts`). The dev server
  defaults it to on and `vite build` to off; set `HEW_PREVIEW=0` or `1` to
  choose.

**One rule for the desktop shell and its page.** The flag has one
resolution, and `shells/tauri/scripts/tauri-policy.mjs` applies it for the
desktop shell: `1` is a preview build, `0` a production build, anything
else an error, and unset or empty is a preview build for `dev` and a
production build for `build`. The wrapper exports the answer (`1` or `0`)
as `HEW_PREVIEW` to the Tauri CLI, so the Rust shell
(`cfg(hew_preview)`), the page `vite dev` or `vite build` serves and the
policy overlay can never disagree, even when the caller's variable was
unset. `--print-args` prints what the wrapper would run, which
`scripts/check-production-artifacts.mjs` and the wall tests read. Use the
shell's package scripts only: the Tauri CLI run directly (`pnpm tauri`,
`cargo tauri`) applies neither the overlay nor the flag. A shell of either
build started with a policy that does not allow the plugin realm's boot
script logs an error and refuses every plugin command with
`plugins_disabled`.

A `vX.Y.Z-pre.N` tag builds every package with the flag on, publishes a
pre-release with no update feed, and deploys the web app to the `preview`
Pages branch. A production tag never sets it, and the release workflow
fails if it finds it set.

**The registry.** `preview-features.json` at the repo root lists every
Preview feature: an id, a name, a one-line state, an owner, and what it
gates (`tools`, `actions`, `dockChips`, `apiCommands`, `behaviors`, and
for a feature that loads code, `loader`; see "Code loading" below).
Nothing is gated anywhere else. The app reads it in `app/src/preview/`,
`crates/api` in `src/preview.rs`, and the desktop shell in
`src/preview_menu.rs`. In a production build an API command of an entry
is left out of the registry, so it appears in no listing, and a call
naming it is refused with `preview_only`. A behavior that is an API
parameter (Follow Me's `twist`, for one) is bound to its command in
`GATED_PARAMS` in `crates/api/src/preview.rs`; the command stays, the
parameter is refused. A behavior that is a value of a live field (the
Library's `profile` category) is bound in `GATED_VALUES`: the value
leaves the command's schemas, a request naming it is refused, and the
handler neither lists nor touches an item that carries it. Refusal copy a
handler writes that would name a Preview feature lives in
`GATED_API_COPY`, with the production wording beside it; the wall test
fails on any other handler string that names one.

**Code loading.** A Preview feature that loads and runs code has entry
points no table holds, so its entry carries a `loader` object and
`"defaultOn": false`. Its switch under Preview features in Settings ▸ Advanced starts off, and
with the switch off a preview build behaves like a production one for
that feature. No entry has a `loader` now: plugins were the first, and
they graduated. The rules stay for the next one. The lists in `loader`,
and how each is kept out of a production build:

| List | What it names | Production build |
|---|---|---|
| `roots` | window roots picked by location hash in `app/src/main.tsx` | `previewBuild && rootAllowed('<id>')` ahead of the hash test; the root's lazy import sits behind the build literal in the importing module, so the bundle has neither |
| `panes` | Settings pages | `paneAllowed('<id>')` in the shared settings list, `app/src/settings/settingsList.ts` |
| `shellCommands` | desktop commands | defined in a module compiled only with `cfg(hew_preview)`, and absent from the handler list every build registers |
| `kernelExports` | exports of the WASM module | `#[cfg(hew_preview)]` in `crates/wasm-api` |
| `cliCommands` | `hew-cli` subcommands | `#[cfg(hew_preview)]` on the match arm, the usage text, the "did you mean" list and the module behind it, so `hew-cli <word> --help` is answered as for any unknown word |
| `storage` | folders, databases and settings-key prefixes | touched only by code in the gated modules |
| `markers` | strings that must not be in a production artifact | scanned for |

A marker is never text a person reads. The catalogs are in every build, so
a translated string marks nothing; the artifact check refuses one.

`rootAllowed`, `paneAllowed` and `loaderEnabled` (`app/src/preview/`)
answer false for an id no entry lists, the reverse of the rule for tools
and commands: nothing they guard is public in any build. A host that
loads code asks `loaderEnabled('<feature>')` before it starts anything.
The switch gates the app's side only. In a preview build the desktop
commands a `shellCommands` list names answer whether the switch is on or
off; what the switch decides is whether the app's UI and loader call
them. An event name a loader feature adds is a `GATED_VALUES` row, as for
any other feature. A production `hew-cli` in `--live` mode (`dispatch`,
`run`, `mcp`) refuses with `preview_only`, before anything is sent, any
method the registry marks as a Preview command, bare or inside
`hew.doc.transact` (`LiveSession::dispatch`, the one place every live
request passes). A method the registry does not know is forwarded, since
a newer app may serve it. `crates/hew-cli/tests/live_preview_wall.rs`
pairs each build of the CLI with a fake app socket that records what it is
sent.

Plugins are in every build and have no switch: nothing runs until a
person installs one, and each plugin has its own. The plugin host starts
in each document window once its document exists. The desktop shell answers
`hew.plugin.list`, `hew.plugin.dev`, `hew.plugin.activity`,
`hew.plugin.console` and `hew.plugin.reload` itself
(`PLUGIN_HOST_METHODS` in `shells/tauri/src-tauri/src/live_router.rs`).
With no document window open it answers `hew.plugin.dev` and
`hew.plugin.reload` with `-32002`. The MCP server of `hew-cli` refuses
every `hew.plugin.*` method but `hew.plugin.list` to an agent.

Both shells' content security policies live in
`shells/csp/policies.json`: a `production` and a `preview` policy for
each shell, a `web.strict` policy, and the `probe` policy the realm
probe is measured under, which no release serves. Every shipped policy
allows the plugin realm's boot script by its hash, and `blob:` scripts;
`preview` equals `production` until a Preview feature needs more. The web
`production` and `preview` policies have `connect-src 'self' blob: https:`, because
the Library reads sources from any `https:` host; `web.strict` is the
web production policy with `connect-src 'self' blob:`.
`HEW_WEB_SOURCES=off` (exactly that value) builds the web page with
`web.strict`, and combined with `HEW_PREVIEW=1` it is a build error. The
desktop shell ignores the flag and its policy does not change.
`shells/web/inject-csp.mjs` picks the web policy by the flags;
`tauri.conf.json` holds the desktop production policy, and
`shells/csp/tauri-overlay.mjs` writes a `--config` overlay for any
other.
A Preview feature that needs a wider policy widens the preview one. The
desktop shell's `dev`, `build` and `e2e:build` scripts run the Tauri CLI
through `shells/tauri/scripts/tauri-policy.mjs`, which adds the
`desktop.preview` overlay (written under `src-tauri/target/`) whenever
the app it builds is a preview build (the rule above). The release
workflow passes the same overlay for a `-pre.` tag and no other, and
after the build `scripts/check-desktop-binary.mjs` checks that the
shell binary holds the whole desktop policy of the tag's flavor and none
of the hashes only `desktop.probe` allows; the check below holds the
wiring to that. The production and strict policies and the desktop
capability files are pinned to copies under `shells/csp/baseline/`, so
changing one takes an edit in both places. Hew sets no cross-origin
isolation header on any tier.

Two features make outside requests: Library sources and the Hew plugin
list (`docs/agents/PLUGINS.md`, "The Hew plugin
list"). On the web the plugin list is fetched by the page
(`app/src/plugins/pluginIndex.ts`) with the Library's fetcher and its
rule for Off; on the desktop the shell fetches it
(`shells/tauri/src-tauri/src/plugins/plugin_index.rs`) and the page
passes only a plugin id and a version. The app asks for the
list when it starts, but only while a plugin installed from the list is
present and the check-sources setting is on. The app never reads `HEW_WEB_SOURCES`: at run time
`webSourcesOff` in `app/src/library/remoteFetcher.ts` reads the page's
own CSP `<meta>` and turns Sources off when `connect-src` allows neither
`https:` nor `*`. A page with no CSP `<meta>` (the dev server, the E2E
servers) is not Off. On the web the fetch is the browser's; on the
desktop it is the Tauri command `remote_fetch`
(`shells/tauri/src-tauri/src/remote_fetch.rs`), and the webview itself
still has no network. Neither writes a source address to the log. The
catalog address is `DEFAULT_CATALOG_URL` in
`app/src/library/catalogUrl.ts`; the build-time variable
`VITE_HEW_CATALOG_URL` replaces it, and an empty value hides the catalog
view. `crates/sources` is on the `CRATES` list of
`crates/wasm-api/tests/no_wasm_panics.rs`. The `hew-cli` subcommands
`library index`, `catalog check` and `catalog build` (production, not
Preview) live in `crates/hew-cli/src/library_index.rs` and `catalog.rs`.
Their plugin halves write `plugins` entries, run the plugin checks and
build `plugin-list.json` (`crates/hew-cli/src/catalog/plugins.rs`). The
tests run against a loopback server, and the loopback allowance
sits behind the `test-loopback` feature, which only the crate's own
tests enable.

A debug build of the desktop shell reads `HEW_EXTRA_CA_PEM`. Set it to
the path of a PEM file and `remote_fetch` trusts the certificates in
that file in addition to the platform's roots, so a test can read
sources from a local `https` fixture without touching the system
keychain. A file that cannot be read or parsed fails every fetch with
`network`. The code is compiled out of release builds, which ignore the
variable.

The plugin realm's boot script is built from `sdk/plugin` (the
`@hew3d/plugin` workspace package) and committed as
`app/src/plugins/boot/boot-1.js` with its hash in `boot-1.hash`. Every
policy pins that hash in `script-src`. Both files are byte-exact
(`.gitattributes` sets `-text` on them), so no checkout rewrites their
line endings. After a change to `sdk/plugin/src/`, run
`pnpm --dir sdk/plugin build`, which replaces the old hash in
`shells/csp/policies.json`, then edit the baselines and `tauri.conf.json`
to match; `app/src/plugins/boot/bootArtifacts.test.ts` fails until all of
them agree with a fresh build.

`scripts/check-production-artifacts.mjs` runs after the production app
build in `scripts/verify.sh`, and in the release workflow for a production
tag. It fails on a production or strict policy or capability file that
left its baseline, an isolation header, a `markers` string or a feature's
state line anywhere in the app build, a `kernelExports` name in the
production kernel's types, a missing plugin export there, and the realm
probe in any build it is given. The kernel `.wasm` and the native binaries
embed the registry's text, so they are checked by export and command
name, not by scanning for markers.

**Adding a feature.** Add its entry to `preview-features.json` and build
the feature as usual. The wall tests walk the registry, so the entry is
covered without a test change: `crates/api/tests/preview_wall.rs`,
`crates/hew-cli/tests/preview_wall.rs`, the live-API test in
`crates/wasm-api`, the native menu test in the shell,
`app/src/preview/wall.test.ts`, and `app/e2e/preview-wall.spec.ts`. A
test of the feature itself runs in the preview build only: in Rust,
`#[cfg(hew_preview)]` (in `crates/api`; other crates check
`api::preview::PREVIEW_BUILD`); in a browser spec,
`requiresPreview('<id>')`. Every name in an entry must be real, and the
tests fail on one that is not.

**Graduating a feature.** Delete its entry, then regenerate the API
artifacts (`REGENERATE_API_ARTIFACTS=1 cargo test -p api --test
generate_artifacts`): the reference and the TypeScript SDK mark each
Preview command, so their diff shows what became public. Remove the
feature's `GATED_PARAMS`, `GATED_VALUES` and `GATED_API_COPY` rows, if it
has any, and its `cfg(hew_preview)` and
`requiresPreview` marks. Removing a feature that will not ship is the same
deletion, with its code. Every entry ends one of those two ways. The
registry is read through at each release, and an entry nobody is
working toward releasing is removed.

**Graduating a feature that loads code.** A `loader` entry is held out of
production by more than the tables, so deleting it is the first step of
several. These are the steps plugins took, in the order that kept each
one checkable.

1. Write the tests first, as one commit that changes no product code.
   Every wall test that says the feature is absent from a production
   build is rewritten to say it is present, and each test of the feature
   loses its `requiresPreview` mark or its `PREVIEW_BUILD` branch. A test
   that a per-person switch turns the feature off is deleted. The failures
   that commit leaves are the work list.
2. Delete the entry. Then delete every call of `loaderEnabled`,
   `rootAllowed` and `paneAllowed` for its id, and every `previewBuild`
   or `__HEW_PREVIEW__` test that stood beside one. Search for the build
   literal as well as the three functions: a gate written as a bare
   `previewBuild` has no feature id to search for.
3. Move the feature's lazy roots and shared types out of
   `app/src/preview/` into the feature's own folder. What stays in
   `app/src/preview/` is the machinery and the features still behind it.
4. Remove the switch for it under Preview features in Settings ▸ Advanced, and decide what each state
   the switch covered means now. A refusal or a message that tells a
   person to turn the switch on has to go, and the condition behind it
   may outlive the switch. For plugins it did: "no window runs a host"
   was also true for a moment at startup, so the request now waits for
   the host, and no refusal took the old one's place.
5. Remove `cfg(hew_preview)` from the feature's code in every crate, and
   the `not(hew_preview)` arms with it. Delete a `build.rs` whose only
   job was the flag. Keep each crate's assertion that its flag agrees
   with the API crate's: the other Preview features still need it.
6. In the desktop shell, move the feature's module out of the folder
   compiled only for preview, add its commands to the handler list every
   build registers, and take its menu ids out of the gated set in
   `src/preview_menu.rs`.
7. Move what the preview policies allowed for the feature into
   `web.production`, `web.strict` and `desktop.production` in
   `shells/csp/policies.json`, then into the three baselines and
   `tauri.conf.json`. A build script that pinned only the preview
   policies pins all of them.
8. Give any root that must still never ship its own build flag. The
   build literal hid the realm probe as a side effect; once plugin code
   was in every build the probe needed `HEW_PROBE=1`, a refusal of that
   flag in release and beta builds, and a scan for the probe in every
   build the artifact check is given.
9. Invert the artifact checks. In `scripts/check-production-artifacts.mjs`
   the feature's paths leave `PREVIEW_ONLY`, its `kernelExports` become
   exports the production kernel must have, and its markers stop being
   scanned for. `scripts/check-desktop-binary.mjs` requires in both
   flavors what it required only in preview. Give each inverted check a
   case that fails, or it passes on an empty directory.
10. Regenerate the API artifacts, as for any feature. Remove the ledger
    rows of refusals that went, and lower the count in
    `corpus/refusals/BUDGET.tsv` to match.
11. Leave storage where it is. Folder names, database names and settings
    keys do not move, so what a person installed or set under a preview
    build is still there in the release. A setting that only the removed
    switch read is ignored from then on.
12. Run both builds' unit tests in full. Two kinds of failure appear only
    now: a test of some other part of the app whose mocks never expected
    the feature to start, and a suite that skipped its setup outside a
    preview build and so had never run in production.
13. Take the `requiresPreview` marks off the browser specs; the helper
    rejects an id the registry no longer holds. A spec that imports
    dev-server modules or depends on a probe build cannot run against a
    production build, so it stays on the preview-shape server, and a
    production smoke set that needs neither covers the feature there.
14. Publish the docs in the same change: the guide chapter, the changelog
    entry, and the agent references that called the feature Preview.
    `app/src/preview/guidePages.test.ts` fails until the names it knew as
    Preview are either public or gone.
15. Drive the feature in a production build before the commit lands. The
    switch had hidden every production path until this point.

**Commits and the changelog.** A commit whose work can only be reached
in a preview build takes the type `preview` in place of `feat`, with the
usual scope: `preview(kernel): …`, `preview(app): …`. `feat` is kept for
what a production build gains, so the history never promises a feature
users cannot find. Where such a commit also changes something in every
build, its body says what. Graduating a feature is the `feat` commit.
`CHANGELOG.md` and release notes do not mention a Preview feature until
it graduates; `app/src/preview/guidePages.test.ts` checks the unreleased
changelog, the README, the roadmap and the published guide for the
names it knows.

**The realm probe.** `/#plugin-probe` runs the sandbox measurements the
plugin design rests on, in a probe build only: `HEW_PROBE=1` at build
time, which the web probe's E2E server and the two desktop probe scripts
set, and which a build given `HEW_RELEASE_VERSION` or `HEW_BETA_SHA`
refuses. `pnpm --dir app exec playwright test e2e/plugin-realm` runs them
in a browser under the `web.probe` policy; `pnpm --dir shells/tauri
e2e:build:probe` then `e2e:probe` runs them in the desktop webview under
`desktop.probe`.

**The plugin frame guard.** The desktop shell registers a Hew-owned
Tauri plugin (`shells/tauri/src-tauri/src/plugins/frame_guard.rs`)
whose init script makes the shell's bridge inert in every frame that is
not a top document; the realm boot script does the same first in the
frames Hew makes. Both come from `sdk/plugin/src/frameLock.ts`, and
`pnpm --dir sdk/plugin build` writes the shell's copy. The bridge test
(`plugins/examples/hostile/surface-bridge/README.md`) needs one build
without it: `pnpm --dir shells/tauri e2e:build:probe-unguarded` sets
`HEW_PROBE_NO_FRAME_GUARD=1`, which `build.rs` accepts only in a debug,
test-mode probe build.

**Running both builds.** `scripts/verify.sh` and `scripts/verify-full.sh`
run both on their own; nothing in them skips the production half (the
browser smoke set narrows which specs run, never which builds). By hand:

```
cargo test -p api                       # production
HEW_PREVIEW=1 cargo test -p api         # preview
scripts/wasm-flavors.sh build-viewer --no-opt       # `use` needs both viewer builds
scripts/wasm-flavors.sh build-viewer-skp --no-opt
scripts/wasm-flavors.sh build preview web --no-opt
scripts/wasm-flavors.sh use preview     # app/src/wasm/pkg is the preview module
HEW_PREVIEW=1 pnpm --dir app dev
scripts/wasm-flavors.sh build production web --no-opt
scripts/wasm-flavors.sh use production
HEW_PREVIEW=0 pnpm --dir app exec playwright test --project=chromium
```

The WASM module carries the API's live half, so each build has its own
module; `preview_build()` on the module says which one it is. The app's
`dev` and `build` scripts ask the module in `app/src/wasm/pkg` and rebuild
it when it is the other flavor, so `pnpm --dir app dev` and
`HEW_PREVIEW=0 pnpm --dir app dev` each start on the right kernel without
the `wasm-flavors.sh` lines. One slot holds one flavor, so each switch is
a rebuild; `wasm-flavors.sh` keeps both built side by side, as the gate
does, and `use` swaps between them in seconds. The dev server's own
builds skip `wasm-opt`, as the gate's do, and `pnpm --dir app build`
rebuilds over either rather than bundle an unoptimized kernel.

**Determinism and replay.** The kernel is required to be bit-for-bit
deterministic — the same input produces the same output on every machine,
including iteration order over any internal collection. This is what makes
recorded sessions replayable as regression tests: a reported bug's input
stream, once captured, becomes a permanent, exact reproducer rather than a
"works on my machine" anecdote. See `docs/dev/DIAGNOSTICS.md` for the full
determinism, logging, and record/replay architecture.

Two bans in `clippy.toml` hold the kernel crates (`kernel`, `inference`,
`tessellate`, `mesh-heal`) to this, and the gate fails on either:

- **No hash collections.** `HashMap` and `HashSet` iterate in an order that
  changes from run to run. Use `BTreeMap` and `BTreeSet`.
- **Transcendentals go through `kernel::trig`.** Kernel crates call the
  math module, never std's transcendental methods (`sin`, `cos`, `tan`,
  their inverses, `atan2`, `sin_cos`, `exp`, `ln`, `powf`, `hypot` and the
  rest). IEEE 754 rounds `+ - * /` and `sqrt` exactly, but not these, and
  std computes them with the platform's C math library on a native build
  and with pure-Rust code in WASM, so the same call gives a different last
  bit on Linux, macOS, Windows and the web. `kernel::trig` is one
  implementation on every target: the `libm` crate, pinned to an exact
  version. Its `hypot` is `sqrt(x² + y²)` as written, for model-scale
  lengths. A function the module lacks is added there, with its pinned
  bits in the module's tests.

A crate outside the kernel whose use never reaches a document (a renderer,
an exporter, a test of one) carries a crate-root `#![allow(...)]` with the
reason written beside it. Code that builds or changes a document, in
`api`, `wasm-api` or an importer, calls `kernel::trig` like the kernel.

### The curves scoreboard

The scoreboard says, case by case, what Fillet and Chamfer do on a set of
test models. Every change to the blend engine is judged against it.

```sh
scripts/scoreboard.sh
```

rebuilds every model under `corpus/curves/` through the Hew API, runs every
case at every size of its sweep, rewrites `corpus/curves/SCOREBOARD.tsv`,
and prints what changed since the last run, cases that got worse first.
`scripts/scoreboard.sh --check` runs the same cases and fails if the table
would change, without writing it. Each run of a case at a size gets one
class:

| Class | Meaning |
|---|---|
| `correct` | A valid, watertight solid that passed the checks below |
| `limit` | Refused, and the refusal names what is in the way |
| `generic` | Refused without a cause a user could act on |
| `wrong` | A result that failed a check, a panic, or an undo that did not restore the model |

A built result is `correct` when the object validates, is watertight, lies
inside the bounds it had before, and moved some volume, but no more than
the size squared times the total length of the object's edges. A plain
round or chamfer must also report the size that was asked for. That
catches a broken or badly oversized result. It does not measure the
surface: a round that is valid but slightly off its true shape still reads
`correct` here. A refusal that says a larger size would fit than the one it
refused is `wrong`, and so is one that names a largest size below a
smaller size the same case's sweep built `correct`.

Every edge of a `correct` result, and of every model as built, must also
read the way its geometry says (`check_edge_classes`): a facet seam of one
surface as a seam, a joint between two tangent surfaces (a fillet's rail,
a corner patch's border) as a tangent joint, and everything else, a miter
inside one blend included, as a hard edge. The structure lines of a curved
part are exactly the tangent joints, so this keeps them honest. A swept
strip's facets claim no surface, so its rail is judged against the strip's
own turn across its section: a facet whose normal parts from the side
face's by no more than it parts from the next strip facet in from the rail
reads as a tangent joint, one 60° or more off reads as the strip's end, a
hard edge, and anything in between fails. The next facet in is the one
across an edge that touches neither end of the rail; a triangle on the
rail has none, so its turn is read one facet further, through the strip
facet beside it that has no rail of its own. Where there are several, the
smallest turn counts, so a doubtful rail fails rather than passes. A rail
with nothing to judge it by fails too: a soft rail, a facet with no strip
facet in from it, or one that turns 60° or more to it. A rail more than
60° off its tangent passes as an end.

`check_edge_classes` takes the result, the solid as it was before the
blend, and the radius the test asked for. The last two are optional, and
a test passes the radius only when the blend is a round. They exist for
two rails that are hard edges on a correct round and that the turn rule
alone fails. Both readings find the strip's facets from the faces' blend
tags and the soft marks on its edges. Neither reads the kernel's station
record, its arcs or its build steps.

A seam ride is a rail that lies along an edge of the solid before the
blend: a round that uses up a whole wall facet lands on the seam at that
facet's far side. The rail passes when both its ends are on the seam,
within the seam's own ends, and the strip facet's normal lies between the
normals of the seam's two faces, or outside them by no more than the
strip's own turn from that facet to the next one in. A concave round may ride only a seam
that is convex on the solid. A convex round may also ride a concave one.
The checker reads which kind the round is from the edge of the earlier
solid that the strip replaced. Without the earlier solid no rail reads as
a ride.

A bridge is where a convex round crosses a valley between two wall
facets. The ball rests on both walls and on the face across the rounded
edge at once. Its rail runs from the ball's contact on one wall to the
point of the valley's seam nearest the ball's center, and on to its
contact on the other wall, and the strip fills the gap between the ball
and the seam. The checker works that ball out from the three planes of
the earlier solid and the asked radius. A rail passes as a bridge when
its ends are the seam point and a contact to 0.001 mm, the seam point is
within the seam's ends and the contact inside its wall face, every other
corner of the strip facet is on the ball to 0.001 mm, and the seam point
is no farther past the ball than 0.165 of the radius (`BRIDGE_FILL_MAX`).
A rail with a bridge's ends that fails one of the other conditions is
wrong, whatever the turn rule says of it. A sound bridge that the turn
rule already reads as a tangent joint keeps that reading. Without the
radius no rail reads as a bridge.

Which refusals name a cause is decided in one place, `class_of_refusal` in
`crates/api/tests/curves_scoreboard.rs`. A refusal it does not list is
`generic`, so a new one that names its cause is added there, in the same
change as the refusal.

The table is checked in. The gate runs the same cases in the preview build
and fails when a fresh run differs from the table, so a change in any case
shows up as a changed line of `SCOREBOARD.tsv` in the pull request. A case
that got worse does not merge without the maintainer's decision.

**Adding a row.** A model is one JSON file in `corpus/curves/`, named for
what it is. `box.json` is the one to copy.

- `title` and `from`: what the model is, and why it is in the set (what it
  tests, or the tutorial, defect or part it came from).
- `build`: the API calls that make the model, in order, each
  `{"method", "params", "as"?}`. `as` labels a call's result, and a later
  call names a value in it as `{"$ref": "<label>#<JSON pointer>"}`, the
  form `hew.doc.transact` uses. A build call that is refused fails the
  run: the model is wrong, not the engine.
- Lengths. A string made of a number and a unit (`"3mm"`, `"2.5cm"`,
  `"0.1m"`, `"1/8in"`, `"-2mm"`) is read as that length wherever it
  appears in `params`. It starts with a digit or a minus sign. A bare
  number is meters, as in the API.
- `cases`: each has an `id`, the swept call (`method`, and `params` with
  the edges named by locator), and `sizes`, a list of lengths with units.
  The sweep sets `distance` for `hew.solid.chamfer` and `radius` for any
  other call; `sweep` names another parameter. `note` says what the case
  is for.
- `before` lists calls made first, at fixed sizes, for a fillet that meets
  an earlier one. If one of them is refused, the case reports that refusal
  at every size, marked `before[n]`.
- A locator that finds no edge, or more than one, and a name that does not
  exist (an object, a profile) fail the whole run, in the swept call and
  in `before`: the row is wrong.
- Run a sweep from very small to past what fits, so the table shows where
  the answer changes.
- State what you know about the shape, and only what you have worked out.
  All three are optional. `fits_to` is a length: every size up to it
  should build, and a refusal at or below it is counted as open work in
  the table's summary (it does not fail the gate). `never_above` is a
  length past which nothing can exist on the shape: a named limit there
  counts as the right answer, and a built result there is `wrong`.
  `volume` is `"less"` or `"more"`, the way the volume has to move; give
  it only when every edge of the case is an outside corner (less) or an
  inside corner (more).
- Better and worse are judged with these statements counted in, so
  changing a `fits_to` or `never_above` can move a case in the comparison
  with no change in the engine.

Never shape a row to get a better class. A refusal or a wrong result on a
real model is what the table is for. Run `scripts/scoreboard.sh`, read the
comparison, and commit the row and the table together.

### The Push/Pull outcome table

The outcome table says what Push/Pull does on a round or chamfer and on
the faces beside one, on the scoreboard's models.

```sh
scripts/pushpull-table.sh
```

rebuilds every model under `corpus/curves/`, rounds and then chamfers each
case's edges at 1 mm and 5 mm, and pushes a fixed sample of blend faces
and of faces beside a blend at several distances, once on a world object
and once with the model inside a component. It rewrites
`corpus/curves/PUSHPULL.tsv` and prints what changed since the last run,
rows that got worse first. `scripts/pushpull-table.sh --check` runs the
same pushes and fails if the table would change, without writing it. It
is a Preview build, like the scoreboard, and shares its target directory.

Each row gets one outcome:

| Outcome | Meaning |
|---|---|
| `edited` | A blend face was pushed and its blend has the size the push asks for |
| `removed` | A blend face was pushed and its blend is gone |
| `carried` | A face beside a blend was pushed and every blend came through at its size |
| `fallback:<cause>` | The blend could not follow for `<cause>`, and the ordinary push then succeeded |
| `refused:<code>` | The push was refused and nothing changed |
| `carried:bystander_lost` | The push carried its blend, but another blend on the object is no longer as it was |
| `diverged:face_not_moved` | The push reported success, the pushed face is not where the push should have put it, and a plain push of the sharp object builds |
| `diverged:<other>` | The kernel's routing and the API disagree about the push |
| `edited:wrong_size` | A blend face was pushed and its blend has some other size |
| `edited:own_not_found` | A blend face was pushed, the blend count is unchanged, and its blend cannot be found |
| `changed:others` | A blend face was pushed and another blend changed |
| `broken` | The harness could not make the call |
| `skipped` | The row could not be run (no readable size, no locator for the face) |
| `panic` | The engine panicked |

A row is worse when it moves from `edited`, `removed` or `carried` to
anything else.

The detail column adds what explains a row:

- `own_size=` is the pushed blend's size after the push.
- `fits_to_exceeded=` (`yes`, `no`, `no?`, `unknown`) says, for a blend
  face refused as too large, whether the size asked for is past what the
  case says fits.
- `sharp=` is the same push on the object with every blend taken off:
  `ok`, or `refused:<error>` when the pull is longer than the part allows.
- `fresh=` is a new blend of the same edges at the same size on that
  pushed sharp object: `builds`, `named_limit:<limit>`, `obstructed`,
  `generic:<refusal>` or `n/a:<why>`. A named limit means the refusal is
  the geometry's; a generic one is the blend engine's to fix.
- `through_cut=yes` marks a success that came from the through-cut,
  because a plain push of the sharp object refuses.

The header of `crates/api/tests/pushpull_table.rs` defines the distances
and the sample.

The script sets `UPDATE_PUSHPULL` for the test: `1` rewrites the table,
`0` checks it. To time or debug one model, run the test directly with
`PUSHPULL_ONLY=<model>` and `PUSHPULL_SCRATCH=1`; a filtered run never
touches the table, and the test refuses `PUSHPULL_ONLY` without
`PUSHPULL_SCRATCH` so a check cannot pass on one model. `PUSHPULL_TRACE=1`
prints progress.

### The determinism golden

`corpus/determinism/golden.tsv` records, for every curves-corpus model as
built, a few extra models (revolve, loft, sweep, shell, deform, booleans)
and one representative size of each blend case
(`corpus/determinism/cases.tsv`), the document's `state_hash` and a hash of
the exact bits of every object's tessellation. The kernel must produce the
same geometry on every platform and in WASM, so the native test
`crates/api/tests/determinism_golden.rs` runs on each platform in the
preview build and prints every row that differs from the table, expected and
actual. `scripts/determinism.sh` rewrites the table (commit it with any
change that moves geometry on purpose), `--check` fails on a difference, and
`--out <file>` writes this machine's table and exits 0, to diff against the
checked-in one. The table is generated on Linux x86_64. The gate checks it
on Linux, and CI checks it and the curves scoreboard on macOS and Windows
on every push to `ready` and `main`.
`node tools/replay-runner/determinism.mjs` runs the same rows through the
WASM kernel (after `scripts/wasm-flavors.sh build preview nodejs` and
`use-node preview`) and lists every row that differs; it exits 0 unless given
`--strict`. A production module cannot run the rows that need a Preview
command; it reports them as unavailable and checks the rest. With
`--strict` it is a gate: `scripts/verify-full.sh` and CI's `replay` job run
it after the replay gate on both modules, and it fails on any differing
row, or on an unavailable one in the preview module. The native table and
the WASM module agree because every transcendental goes through
`kernel::trig` (above), so a row that differs only in WASM is a call that
bypassed it, or another platform difference, and is a bug to find, not a
row to regenerate.

## 8. Dependencies & toolchains

Everything Hew builds with is pinned to an exact version. A bot proposes
changes to those pins, and the maintainer lands them once a month as one
commit. A security fix lands when it appears, as a commit of its own.

The pinning is not fussiness. `rust-toolchain.toml` used to say
`channel = "stable"`, which resolves to a different compiler depending on when
and where you run it — and a Clippy lint added in a newer stable failed CI on
a change that was clean on the machine that wrote it. There was no local
command that could have caught it. Meanwhile the actual libraries were already
frozen: both `Cargo.lock` and `pnpm-lock.yaml` are committed and CI installs
with `--frozen-lockfile`, so nothing moved unless someone moved it by hand,
which nobody did. Floating toolchains and frozen libraries is exactly backwards.

**Where each pin lives.** Change any of these by editing the file; there is no
second place to keep in sync.

| Pin | File |
|---|---|
| Rust toolchain | `rust-toolchain.toml` |
| Node.js | `.node-version` |
| pnpm | `packageManager` in the root `package.json` |
| wasm-pack | `scripts/install-wasm-pack.sh` |
| tauri-driver | `.github/workflows/desktop-e2e.yml` |
| binaryen (wasm-opt, Windows-on-ARM only) | `.github/workflows/release.yml` |
| GitHub Actions | commit SHAs in `.github/workflows/*.yml` |
| Rust crates | `Cargo.lock`, `shells/tauri/src-tauri/Cargo.lock` |
| npm packages | `pnpm-lock.yaml` |

Actions are pinned to a commit SHA rather than a tag, with the version in a
trailing comment. A tag is mutable: `@v4` is whatever its owner last pointed
it at, which is a supply-chain hole in a workflow that holds release signing
keys.

One deliberate exception exists to "one version of a thing", forced by an
upstream constraint rather than chosen: **`site/` builds on TypeScript 6**
where `app/` and `shells/tauri` use 7, because `@astrojs/check` accepts only
`^5 || ^6`.

It is pinned where it applies, with the reason and the condition for removing
it written beside the pin. Nothing else should acquire a second version of a
shared tool without the same treatment.

**`libm` is held to an exact version** (`=0.2.16` in the root `Cargo.toml`,
where every other crate takes a caret range and leaves the pin to
`Cargo.lock`). It computes the kernel's transcendentals (`kernel::trig`), and
a new release may round one of them differently in the last bit, which moves
geometry. The pinned bits in `kernel::trig`'s tests, the determinism golden
and the replay fixtures are there to catch such a change. Take a bump only
on purpose, and regenerate whichever of them it moves in the same change.
Renovate does not propose `libm`, so a bump never arrives with the monthly
updates.

**How they get bumped.** [Renovate](https://docs.renovatebot.com) proposes
updates and merges nothing. The maintainer lands them with the dependency
catch-up, a procedure kept in `.claude/skills/deps-catchup/SKILL.md`.
`.github/renovate.json5` holds the settings and is commented in full.

Renovate works on the first Monday of each month. It prepares one branch per
group: cargo patch and minor updates, npm patch and minor updates, GitHub
Actions, each toolchain on its own, and each major on its own. Six sets of
packages that have to move together, or that need a check of their own, get
a branch each: three.js, Playwright, Tauri, WebdriverIO, `windows-sys` and
vitest. A release has to be three days old before Renovate proposes it, and
a major fourteen. No workflow runs on these branches, and none gets a pull
request unless someone ticks its box on the Dependency Dashboard issue.

The catch-up turns those branches into one commit:

1. It takes each branch's changes to manifests, toolchain pins and workflow
   files. It ignores the branch's lock files.
2. It re-resolves the five lock files, so every package moves to the newest
   version its manifest range allows. Transitive packages move here too. A
   sixth, `crates/release-gate/Cargo.lock`, is refreshed only when a
   requirement that crate's manifest mirrors has changed.
   pnpm applies the same three-day cooldown, set in `pnpm-workspace.yaml`.
   Cargo and the two workers' npm lock files have no cooldown.
3. It builds, runs the tests for what changed, runs the audit, and drives a
   draw and a push/pull in the web app. When anything under `shells/tauri/`
   changed, it also builds the desktop shell and drives the same flow there.
4. It commits the result as `chore(deps): dependency catch-up`, with the
   maintainer as author.

The maintainer merges that commit and pushes it to `ready`, where the
pipeline proves it like any other change. Renovate removes a branch once it
no longer proposes that update.

**A security fix does not wait for the month.** Renovate opens a pull request
for it at once, labeled `security`, and the pipeline runs on that pull
request. Nobody merges it. The security form of the catch-up takes that one
update, lands it as `fix(deps): security catch-up for <package>`, and Renovate
closes the pull request afterwards. An npm fix less than three days old also
needs an entry in `minimumReleaseAgeExclude` in `pnpm-workspace.yaml`, or
pnpm refuses to install it. The catch-up adds the entry and removes it at a
later run.

**An update that breaks something is fixed or held.** It gets one diagnosis
and one fix. It is held instead when that fix fails, when the fix would
change a behavior contract (a refusal code, the file format, the wasm-api
surface, a kernel result), or when it needs a design decision. No test is
weakened to take an update. A major that needs more than the edits a compiler
or linter error names, or that touches a kernel crate, waits for a person.

**A hold is written in two places.** A rule in `.github/renovate.json5` stops
Renovate from proposing the version, and its comment gives the reason and
the condition for deleting it. A tilde or exact requirement in the manifest
stops the re-resolution from reaching it, because re-resolving reads only the
manifests. `.claude/skills/deps-catchup/ledger.md` lists every hold with the
manifest line that carries its bound and the command that shows the resolved
version. It also lists the majors that are waiting.

**Desktop updates get a local check only.** Tauri, WebdriverIO and
`windows-sys` updates ride in the catch-up commit. No blocking job launches
the desktop shell or compiles it for Windows, so the catch-up's own desktop
run is the one check before `main` moves. After the push, read Desktop E2E on
the `ready` run and, when `windows-sys` moved, the next Windows nightly. A
red result there means a revert or a fix forward.

**A catch-up that changes a workflow file takes two pushes.** Push it to
`ready` first. The run proves it, and `land` declines to move `main`, because
the pipeline's own token cannot publish workflow changes. Then push the same
commit to `main`. Any other catch-up takes the one push to `ready`.

**A Playwright or three.js update can move the visual goldens.** The
`e2e-visual` job then fails on `ready` and nothing lands. Regenerate the
goldens on `ready` and land them as a follow-up commit;
`app/e2e/visual/README.md` has the steps.

**Whether a dependency is admissible at all** is a separate question from
whether it is current, and `deny.toml` answers it: an advisory database check,
a license allow-list, and a crates.io-only source restriction, run daily over
both cargo workspaces by `.github/workflows/audit.yml` alongside `pnpm audit`.
The source restriction is the mechanical half of rule 7 — it makes SDK-derived
code unable to arrive as a git dependency without a reviewed edit to that file.
It cannot judge provenance, which is what rule 7 is actually about; that still
takes a person. Run it yourself with:

```sh
cargo deny check
cargo deny --manifest-path shells/tauri/src-tauri/Cargo.toml --config deny.toml check
pnpm audit --prod
```

