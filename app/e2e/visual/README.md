# Visual-regression goldens

The **render** regression net — the only place we diff pixels against a committed
golden PNG. Everything else in `e2e/` asserts *logic* (state hashes, object
counts) via the harness; this catches what logic can't see: shading,
tessellation, and camera drift in the WebGL viewport.

Kept deliberately tiny (docs/dev/DEVELOPMENT.md, strategy 3 — "visual goldens, sparingly").
Most regressions belong one layer down, in the harness specs.

## How it's pinned

Goldens are reproducible because the render is **fully software and version-locked**:

- **Project `visual`** (`playwright.config.ts`) — fixed `800×600` viewport,
  `deviceScaleFactor: 1`, and Chromium forced onto **ANGLE-SwiftShader**
  (`--use-angle=swiftshader`). No real GPU is involved.
- That SwiftShader ships *inside* Playwright's pinned Chromium, so two machines
  on the same `@playwright/test` version rasterize byte-for-byte the same — host
  GPU, drivers, and OS are out of the loop.
- The scene is built by the harness (`drawBox` + `pushPull`) under a fixed
  camera, so geometry and framing are deterministic.
- No masks (since the re-baseline): the pre- floating panels
  the specs used to mask are gone, and the Studio chrome overlapping the
  canvas crop (contextual dock, viewport HUD) is deterministic per scene, so
  it is part of each golden. An intended chrome change therefore *is* a
  golden refresh — that's working as designed.

A small tolerance (`maxDiffPixelRatio: 0.02`, `threshold: 0.2`, animations off)
in the global `expect.toHaveScreenshot` absorbs sub-pixel AA noise.

## Running

```bash
pnpm --dir app e2e:visual          # check against committed goldens
pnpm --dir app e2e:visual:update   # regenerate goldens (see caveat below)
```

Goldens live in `box.spec.ts-snapshots/<name>-visual-linux.png`. The `-linux`
suffix is the runner platform — CI is Linux, so commit the Linux goldens.

## The golden contract (read before `--update`)

Regenerate **only** when a render change is intended (and reviewed by eye), or
when bumping `@playwright/test` to a Chromium build that rasterizes differently.
A golden refresh is a reviewable change to a checked-in PNG — never a reflex to
make CI green.

This lane **blocks** CI, so a diff it flags stops the build until the goldens
are either fixed or refreshed. A renderer regression that arrives with a
three.js or Playwright update fails here, before it reaches `main`.

When the diff is not a real regression, regenerate **on the CI runner**, so
the committed golden matches what CI rasterizes. The usual case is the monthly
dependency catch-up: it brings a new Playwright, the `e2e-visual` job fails on
`ready`, and `main` stays where it was. The steps:

1. Trigger the **Regen Visual Goldens** workflow
   (`.github/workflows/regen-visual-goldens.yml`) from the Actions tab and
   select the branch whose run failed. For a catch-up that is `ready`. The
   workflow regenerates on the runner, proves the fresh PNGs pass against
   themselves, and uploads them as a `visual-goldens` artifact. It does
   **not** commit or push anything.
2. Download the artifact and copy its `*-snapshots` directories over
   `app/e2e/visual/`.
3. Look at every changed image beside its old version. A change the browser
   or renderer update does not explain is a regression: commit nothing and
   find the cause.
4. Commit the PNGs as a new `test(visual): ...` commit on top of the commit
   that failed. Do not amend that commit; it is already on `ready`.
5. Push `ready` again.

For a catch-up, the goldens form of the procedure in
`.claude/skills/deps-catchup/SKILL.md` does steps 2 to 4.

Manual equivalent, on the runner:

```bash
pnpm --dir app exec playwright test --project=visual --update-snapshots
```

(A dev-box regen on the same `@playwright/test` version is normally
byte-identical — SwiftShader is bundled with the pinned Chromium — but the
runner is authoritative when they disagree.)

Playwright writes the actual + diff PNGs into `test-results/` on failure; the
`playwright-report` artifact (uploaded on failure in CI) shows the three-up
expected/actual/diff view.
