# Hew — Agent Instructions

Hew is a cross-platform 3D modeler: SketchUp's interaction model (draw on
faces, push/pull, pervasive inference snapping) on a solids-first data
model where every closed extrusion is a discrete, watertight Object and
combining Objects is always explicit.

Start with these documents — they are the source of truth:

- `docs/dev/DEVELOPMENT.md` — setup, commands, repository layout, and the
  **non-negotiable rules**. Code comments across the kernel cite these as
  "DEVELOPMENT.md rule N". Read them before changing anything.
- `docs/agents/ARCHITECTURE.md` — the data model and crate topology.
- `docs/dev/HEW_FILE_FORMAT.md` — the native format spec; it must be updated
  in the same commit as any serialization change.
- `docs/agents/ROADMAP.md` — the exhaustive inventory of what exists
  and what's planned; code comments cite it by section. (The thin
  `docs/ROADMAP.md` is the human-readable summary for users.)

## Quick reference

- Build all crates: `cargo build --workspace`
- While working: the tests for what you touched. One lane of
  `scripts/verify.sh` (`rust`, `web`, `tauri`, `wasm`, `gate`, `wall`)
  counts.
- Before a change merges, once, on the change's branch after its last
  rebase: `scripts/verify.sh --changed`. Run on `main` it checks nothing.
- Full gate: the pipeline, on the `ready` branch. The maintainer pushes
  `main:ready`; a green run fast-forwards `main`. Agents never push, to
  `ready` or anywhere.
- `scripts/verify.sh` with no lane and `scripts/verify-full.sh` run the
  pipeline's checks locally, and `scripts/ci-local.sh` runs the
  pipeline's Linux jobs in containers. Do not run any of them unless the
  maintainer asks. This overrides any saved note that says to run one
  before a commit, a merge or a push.
- A failed check is not rerun until something has changed: a source edit,
  or an environment fix the diagnosis names. One rerun of the single
  failing test, to tell a flake from a defect, is the exception.
- Look up a commit's pipeline result by commit, not with a list filtered
  to `main`: a landed commit's run is on `ready`.
- WASM build: `pnpm --dir app wasm` (the production kernel unless
  `HEW_PREVIEW=1`; the dev server builds the preview kernel it needs on its own)
- UI dev server: `pnpm --dir app dev`
- Desktop shell dev: `pnpm --dir shells/tauri dev`

## Ground rules for agents

- The stack (Rust kernel → WASM, TypeScript/React UI, three.js on WebGL2,
  Tauri desktop shell) is settled. Don't relitigate it without explicit
  maintainer approval.
- Kernel crates (`kernel`, `inference`, `tessellate`) stay free of UI,
  I/O, and network dependencies; the WASM boundary lives only in
  `crates/wasm-api` and `crates/wasm-viewer`.
- Kernel work is spec-first: signatures + executable specs + property
  tests land with the implementation. Never weaken or delete a failing
  test to get green.
- **The Guiding Light** (DEVELOPMENT.md section 3, above the numbered
  rules) outranks habit: an action a person takes in the app succeeds, by
  adapting the geometry if needed. If no valid result exists, the app
  shows it blocked in red before the click. A refusal after the attempt
  is a defect. Departing from this needs proof, and the maintainer's
  approval.
- No silent geometry repair applies to what Hew does on its own (reading
  a file, import, heal on import, replay). It is not a reason to refuse
  an action a person directs.
- Differences under 0.01 mm (`tol::MAKING`) are never a reason to refuse.
- A new refusal needs a row in `corpus/refusals/LEDGER.tsv`, and one a
  person can reach needs the maintainer's decision. A design's one-pager
  lists every refusal the design adds, with its ledger class.
- A review of a change that touches a tool or a kernel operation carries
  one lens for new refusals, new blocked states and silent no-ops.
- A playtest records every refusal toast it sees, with the code from the
  log line and its ledger class. A toast for a `prevented` refusal, or a
  completed action that silently does nothing, fails the playtest.
- Every solid Hew creates is watertight. That never changes.
- SketchUp versions are 3 to 8, then the years 2013 and later. A header's 13 to 27 is Skpwright's internal number: anything a person reads says "SketchUp 2014", never "14", and there are no releases 9 to 12.
- Ask before: adding a dependency to kernel crates, changing the file
  format, changing the public wasm-api surface, or cross-crate refactors.
- The licensing wall is absolute: nothing derived from the SketchUp SDK
  enters this repo or its dependency chain (see CONTRIBUTING.md).

## Commit conventions

- Author and committer are the human contributor — never a bot or agent
  identity.
- Titles follow [Conventional Commits](https://www.conventionalcommits.org/)
  with an optional scope: `fix(kernel): …`, `docs: …`.
- No `Co-Authored-By` trailers and no AI or tool attribution anywhere in
  a message.
- Bodies are impersonal and timeless: what the change does and why. No
  dates, no internal task IDs, no references to private infrastructure.
- Every commit is signed off (`git commit -s`) per the DCO requirement
  in CONTRIBUTING.md.
