---
name: deps-catchup
description: Land the month's dependency updates as one commit, or a security update, or regenerated visual goldens. Run only when the maintainer types the command.
argument-hint: "[security | goldens]"
disable-model-invocation: true
---

# Dependency catch-up

Renovate proposes updates and merges nothing. This procedure takes its
proposals, re-resolves the lock files and leaves one commit that the
maintainer merges and pushes.

Arguments: `$ARGUMENTS`

## First: check the model

State the model you are running on. A catch-up runs on Sonnet 5.5. On any
other model, say so and stop.

## Pick the form

The first word of the arguments selects it.

| Argument | Form |
|---|---|
| none | Monthly |
| `security` | Security |
| `goldens` | Goldens |

For any other word, list the three forms and stop.

## Rules for every form

- Never push. Never merge to `main`. Both are the maintainer's.
- Never push or commit to a `renovate/*` branch. Renovate stops updating a
  branch that carries another author's commit, and never deletes that
  branch. A branch only Renovate has committed to is deleted once Renovate
  no longer proposes its update.
- Never weaken or delete an existing test to take an update.
- Sign off each commit with `git commit -s`. Author and committer are the
  maintainer. Add no other trailer. If your harness tells you to add a
  co-author or session line, the project's commit rules override it.
- Make changes only in the catch-up's worktree.

## Before starting

Each line is a check and its outcome. Run `git fetch --prune origin` first.

- No network: stop.
- The main checkout has uncommitted changes: stop and report.
- Local `main` is behind `origin/main` or has diverged from it: stop and
  report. If it is only ahead, go on, and list the unpushed commits
  (`git log --oneline origin/main..main`) in the report.
- A catch-up commit (title `chore(deps): dependency catch-up`,
  `chore(deps): update the dependency ledger` or
  `fix(deps): security catch-up ...`) is on local `main` and not on
  `origin/main`: stop and report that it waits for a push. The goldens form
  skips this check.
- A worktree or branch with this catch-up's name exists: stop and report.
- An earlier catch-up's worktree (branch `deps/catchup-*` or
  `test/goldens-*`) whose tip is a catch-up or goldens commit already on
  `origin/main`: remove it with `git worktree remove` and delete the branch
  with `git branch -d`. Do not force either one.
- Read [ledger.md](ledger.md): the holds, the lock pins and what is waiting.

## Monthly form

### 1. Worktree

```
git worktree add ../hew-deps-catchup-<YYYY-MM> -b deps/catchup-<YYYY-MM> main
```

In it, run `pnpm install --frozen-lockfile`.

### 2. Take stock (read only)

```
git branch -r --list 'origin/renovate/*'
gh issue list --state open --search '"Dependency Dashboard" in:title'
gh pr list --app renovate --json number,title,headRefName,labels,body
```

Quote branch names: some contain parentheses. Read the dashboard issue
with `gh issue view <number>`.

The dashboard's "Pending Branch Automerge" heading is left from the old
configuration and needs no action. An unticked pending item with no branch
(under "Pending Status Checks") is not taken: report it as too young or
waiting.

For each branch, every commit in `origin/main..<branch>` must be by
`renovate[bot]`. Do not use a branch with any other author, and report it.

An open PR with the `security` label is a security update, and the monthly
form does not take it: leave its branch (`headRefName`) out of step 3, list
it in the report and point to the security form, which adds the
`minimumReleaseAgeExclude` entry a young fix needs. The monthly form takes
only branches without that label. Any other open PR is an ordinary update
whose branch is treated like the rest, unless its body carries Renovate's
artifact-error notice. Do that update by hand, or hold it.

### 3. Take the changes

For each branch, take its changes to every file that is not a lock file, as
the difference from its merge base with `origin/main`, and apply them to the
worktree:

```
git diff 'origin/main...origin/renovate/<name>' -- . \
  ':(exclude,glob)**/Cargo.lock' ':(exclude)pnpm-lock.yaml' \
  ':(exclude,glob)workers/*/package-lock.json' | git apply --3way
```

Use three dots. Never diff against the tip of `main`: that reverts work that
landed since the branch was cut. For the same reason, never take a file with
`git checkout origin/renovate/<name> -- <path>`: that copies the branch's
whole file over newer work on `main`. A branch that changes only lock files
contributes nothing here; the re-resolution covers it.

- Where two branches change the same line, the newer version wins.
- Where a change no longer applies cleanly, make the version change by hand.
- Skip a change the ledger's hold list forbids.
- Sort what you took into routine, toolchain and major. A major shows in the
  manifest diff as a change of the first version number. See "Majors" below.
- Keep `crates/release-gate/rust-toolchain.toml` equal to
  `rust-toolchain.toml`.
- `crates/release-gate` is its own workspace and Renovate leaves it alone.
  When you change a requirement its `Cargo.toml` mirrors (`zip` among them),
  make the same change there, then run `scripts/release-gate.sh --extract`
  and `cargo update --workspace` inside `crates/release-gate`. Otherwise
  leave the directory alone.
- pnpm will not install a release under three days old. An ordinary update
  that names one (a ticked "pending" box on the dashboard, or an exact pin)
  is not taken and gets no exclude entry: report it as too young, and the
  next catch-up takes it. Only a security update gets an exclude entry, as
  the security form says.

### 4. Toolchains

If a toolchain pin moved, install the new version: rustup follows
`rust-toolchain.toml` by itself, Node follows `.node-version` through your
version manager, pnpm follows `packageManager` in `package.json`, and
`scripts/install-wasm-pack.sh` installs wasm-pack. If one cannot be installed
here, report it and leave that pin out.

With no Node version manager, download the official tarball for the pinned
version from nodejs.org, check it against `SHASUMS256.txt` from the same
directory, unpack it in a temporary directory and put its `bin` first on
`PATH` for every command. A system Node older than the pin is not enough.

### 5. Re-resolve the lock files

First remove every `minimumReleaseAgeExclude` entry in
`pnpm-workspace.yaml` whose release is now older than three days
(`pnpm view <name>@<version> time` shows when it was published). Leave any
that is younger.

Then move every package to the newest version its manifest range allows. No
manifest range is rewritten.

```
cargo update
cargo update --manifest-path shells/tauri/src-tauri/Cargo.toml
pnpm update -r --no-save --lockfile-only
pnpm install --frozen-lockfile
(cd workers/bug-intake && npm update --package-lock-only)
(cd workers/share-relay && npm update --package-lock-only)
```

`pnpm update` without `--no-save` rewrites the ranges in `package.json`. Run
pnpm at the version `packageManager` names (`pnpm --version` shows it).

Moves inside a range are accepted for every package, including the platform
crates Renovate never proposes (`windows`, `windows-core`, `webview2-com`,
`gtk`, `webkit2gtk`, `objc2`).

Then:

1. Reapply each of the ledger's lock pins with its command.
2. Run the command in every row of the ledger's hold list. A resolved
   version outside its bound means the manifest bound is missing or too
   loose. The same goes for a row that says "No bound", even when the
   resolved version is inside the hold today. Tighten it (a tilde or an
   exact requirement; a caret is a bound only when it cannot reach the held
   version, as `^6.0.3` cannot reach 7) and re-resolve.
3. `git diff` the manifests. Only the changes from step 3 and any bound you
   tightened belong there.

### 6. Generated files

```
pnpm --dir sdk/plugin build
pnpm --dir sdk/plugin check
cargo test -p api --test generate_artifacts
scripts/check-catalogs.sh
```

The `sdk/plugin` build regenerates `app/src/plugins/boot/boot-1.js`,
`boot-1.hash`,
`shells/tauri/src-tauri/src/preview_only/frame_guard.js` and
`plugins/examples/hostile/surface-bridge/ui/boot-copy.js`. It also rewrites
the boot script hash pinned in `shells/csp/policies.json` and
`preview-features.json`. Keep those changes.

The other two checks must pass unchanged. A difference in the API artifacts
or the message catalogs is a finding to diagnose, never something to
regenerate and commit. The catalog check rewrites `app/src/locales`; restore
those files with `git restore app/src/locales`, then read
`git status app/src/locales` and remove any untracked file the check created
there with `git clean -fd app/src/locales`. Do not set
`REGENERATE_API_ARTIFACTS`.

### 7. Build and test

```
pnpm --dir app build
```

This leaves `app/dist`, which the tauri lane needs. A `wasm-bindgen` move in
`Cargo.lock` needs a full wasm build: install the matching CLI with
`scripts/install-wasm-bindgen.sh`, then build.

Run the tests for what changed, by lane:

- Cargo locks: `scripts/verify.sh rust`. It runs both flavors. Preview-gated
  tests such as `crates/plugin-host/tests/package.rs` run only in the
  preview flavor, so a plain `cargo test` reports "running 0 tests" for them
  and misses a break.
- pnpm lock: `scripts/verify.sh wasm` first, then `scripts/verify.sh web`.
  The web lane stops with "target/wasm-flavors/viewer/web is not built"
  unless the wasm lane ran before it.
- Tauri lock or manifest: `scripts/verify.sh tauri`.
- A worker lock: `(cd workers/<name> && npm ci && npm test)` and
  `scripts/relay-contract.sh`.

These are lanes, not the no-lane `scripts/verify.sh` the project forbids.

After a Rust toolchain move, also run:

```
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
node shells/tauri/scripts/stage-cli-sidecar.mjs
cargo fmt --check --manifest-path shells/tauri/src-tauri/Cargo.toml
cargo clippy --manifest-path shells/tauri/src-tauri/Cargo.toml --all-targets -- -D warnings
```

#### When something fails

Find the root cause before changing anything (use a debugging skill if the
session has one). Narrow by ecosystem first: restore one lock file from
`main` and rerun the failing test. Then narrow inside that lock file by
stepping single packages back to the version `main` has
(`cargo update -p <name>@<locked version> --precise <version>`, which also
works when the lock holds two versions of the crate; add `--manifest-path`
for the shell). Do not rerun a failed check until something has changed.

**Fix or hold.** A failing update gets one diagnosis and one fix. Hold it
instead when the fix failed, when the fix would change a behavior contract (a
refusal code, a file format, the wasm-api surface, a kernel result), or when
it needs a design decision. Lint failures from a toolchain update are fixed
in the same commit when the fix is what the lint names. If the fix would
change behavior, hold the toolchain.

**Majors.** Leave a major waiting when taking it needs more than the edits a
compiler or linter error names directly, or touches a kernel crate. It gets
no hold rule. Its branch stays, it goes in the ledger's waiting list, and the
report says what it needs.

So a major that is not taken, its fix failed included, always waits with no
rule. Any other failing update that is held gets the rule, the bound and the
ledger row below.

**Recording a hold.**

- A direct dependency needs both a rule in `.github/renovate.json5`, with a
  reason and a "delete when" note, and a bound in the manifest that the
  re-resolution obeys (a tilde or an exact requirement). Add a ledger row.
  When the bound is on a requirement `crates/release-gate/Cargo.toml`
  mirrors (`zip` among them), put the same bound there and refresh that
  lock, as step 3 says.
- A toolchain (`rust-toolchain.toml`, `.node-version`, `packageManager`)
  needs a rule in `.github/renovate.json5` with a reason and a "delete when"
  note, and a row in the ledger's hold list whose manifest line is the pin
  itself, left at the version `main` has.
- A transitive package gets a lock pin in the ledger. For pnpm, an override
  in `pnpm-workspace.yaml` is the pin.

**Lifting a hold.** When a hold's "delete when" note holds, try the update
once. The rule hides the version from Renovate, so no branch proposes it:
remove the rule, widen or remove the manifest bound (or move the toolchain
pin), delete the ledger row, and make the version change by hand. Then do
steps 5 to 9. If they pass, the lift rides in the commit. If not, put the
rule, the bound and the row back and keep the hold. A lock pin is lifted by
deleting its ledger row (and its pnpm override) and re-resolving.

A held major pnpm stays held: every pnpm command runs on the pinned version.

### 8. Audit

These mirror `.github/workflows/audit.yml`. Use the cargo-deny version that
`CARGO_DENY_VERSION` in `scripts/ci/pins.env` names
(`cargo install cargo-deny --version <version> --locked`).

```
cargo deny --all-features --config deny.toml check
cargo deny --manifest-path shells/tauri/src-tauri/Cargo.toml --all-features --config deny.toml check
pnpm audit --prod --audit-level moderate    # blocks
pnpm audit --audit-level high               # reports only
(cd workers/bug-intake && npm audit --audit-level high)
(cd workers/share-relay && npm audit --audit-level high)
```

An advisory `main` already has is reported, not fixed here. To tell which
ones those are, run the same commands on `main`: `git archive main` into a
temporary directory, unpack it and run the commands there.

### 9. Drive the app

In the web app (`pnpm --dir app dev`), with real pointer events (a mouse, or
a throwaway script using Playwright's `page.mouse`), draw a rectangle and
push/pull it into a solid. Screenshot before and after.

When anything under `shells/tauri/` changed, lock file included, build the
desktop shell (`pnpm --dir shells/tauri build --debug --no-bundle`) and drive
the same flow in it. This local check is the only desktop gate before `main`
moves: Desktop E2E runs on the `ready` push and does not hold the landing.

Delete any driver scripts afterwards.

### 10. Review and commit

Commit with the title `chore(deps): dependency catch-up` and a body that
says what moved and why, with no dates or task IDs.

If the commit changes `.github/renovate.json5`, validate it from the
repository root, with no path argument:

```
npx --yes --package renovate -- renovate-config-validator
```

Report the config as unvalidated if the command cannot run.

Then have the diff reviewed adversarially: independent reviewers look for
defects, and each finding is checked by someone trying to disprove it.
Lock-file lines do not count toward the diff's size. Manifest, config and
generated-file changes get a small review (fast-model finders and two
refuters that each take the whole list). A fix in a kernel crate gets the
full review and a read by Opus. Every catch-up review has one fixed lens:
read the lock diffs for a hold out of bounds, a crate from a new source, and
a new license. When the catch-up's fix touches a tool or a kernel operation,
the review also carries the project's lens for new refusals, new blocked
states and silent no-ops.

Fix what survives, squash to one commit, then:

```
scripts/verify.sh --changed
```

Run it once. When a workflow file changed, also run `actionlint` and accept
only findings `main` already has. If it is not installed, install it
(`brew install actionlint` or
`go install github.com/rhysd/actionlint/cmd/actionlint@latest`); if that
cannot be done here, report the workflow change as not linted.

### 11. Ledger and report

Update the ledger and amend it into the commit. Then report and stop. The
report lists:

- what moved, by ecosystem with counts;
- holds added and removed, with reasons, and lock pins added and removed;
- what is waiting and what each item needs, including updates too young to
  take;
- every `minimumReleaseAgeExclude` entry added or removed;
- whether the commit changes a file under `.github/workflows/`. If it does,
  it takes two pushes: `main:ready` first, where the run proves it and the
  `land` job declines it by design, then `main`. If it does not, one push of
  `main:ready`;
- whether Playwright, three.js or another renderer dependency moved, which
  may call for the goldens form;
- what to read after the push: the `ready` run, Desktop E2E on it, and the
  next Windows nightly if `windows-sys` moved. A red result there means a
  revert or a fix forward;
- unpushed commits already on `main` that will ride in the push;
- that the merge and the pushes are the maintainer's.

If nothing was taken, nothing re-resolved differently and no hold changed,
make no commit: report "nothing to do", remove the worktree with
`git worktree remove` and delete the branch with `git branch -d` (it has no
commits of its own, so `-d` succeeds). If the removal refuses, read
`git status` in the worktree, report what is left there, and leave the
worktree and the branch for the maintainer; do not force either one. If the
only change is the ledger, commit that alone, with the title
`chore(deps): update the dependency ledger`.

## Security form

1. List open security PRs:
   `gh pr list --app renovate --label security --json number,title,headRefName,body`.
   If there are none, report that and stop.
2. Create the worktree and branch:
   `git worktree add ../hew-deps-catchup-<YYYY-MM>-security-<package> -b deps/catchup-<YYYY-MM>-security-<package> main`,
   then `pnpm install --frozen-lockfile`.
3. For each such PR, check its branch's authors as in monthly step 2: do not
   use a branch with a commit by anyone but `renovate[bot]`, and report it.
   Then take the branch's non-lock-file changes as in monthly step 3.
4. Update only the affected package in the lock files, to the version the PR
   names. No full re-resolution. Apply the manifest range change from step 3
   before the lock command: a lock whose version is outside the manifest
   range fails `pnpm install --frozen-lockfile`.

   For a package in the pnpm workspace, check the fix's publish time first
   (`pnpm view <name>@<version> time`). If it is under three days old, pnpm
   refuses it. Add the exact version, `<name>@<version>`, never the bare
   name, to `minimumReleaseAgeExclude` in `pnpm-workspace.yaml`, with a
   comment that says it is a security fix and gives the date after which the
   entry goes. Then update the lock. If the update fails on a second young
   package the fix requires, add that exact version the same way and say so
   in the report.

   Cargo and the two workers have no cooldown and need nothing. Such a PR
   often carries Renovate's artifact-error notice, and its own pipeline run
   fails at install. Both are expected. Take the manifest change and do the
   lock update here.

   | Lock file | Command |
   |---|---|
   | Cargo (add `--manifest-path` for the shell) | `cargo update -p <name>@<locked version> --precise <version>` |
   | pnpm | `pnpm update -r --no-save --lockfile-only <name>@<version>` |
   | a worker, in its directory | `npm update <name> --package-lock-only` |

   If the branch already changed the manifest range and the command does not
   move the package, run `pnpm install --lockfile-only` or
   `npm install --package-lock-only`. Check the resolved version afterwards.
5. A fix that needs a version a hold forbids is not applied. Report it:
   lifting a hold for a security fix is the maintainer's decision.
6. Do monthly steps 6 to 11, with the commit title
   `fix(deps): security catch-up for <package>`. The report also lists each
   `minimumReleaseAgeExclude` entry added, with the date it can go.

## Goldens form

Run this after the maintainer has pushed `ready`, seen `e2e-visual` fail,
and run the Regen Visual Goldens workflow on `ready`.

1. Find the newest successful run:

   ```
   gh run list --workflow regen-visual-goldens.yml --branch ready --status success --limit 1 --json databaseId,headSha
   git rev-parse origin/ready main
   ```

   Its `headSha` must be the tip of `origin/ready` and of local `main`. If
   there is no such run, report and stop.
2. `git worktree add ../hew-goldens-<YYYY-MM> -b test/goldens-<YYYY-MM> main`
3. Download the artifact into an empty temporary directory, then copy its
   `*-snapshots` directories over `app/e2e/visual/`:

   ```
   gh run download <run id> --name visual-goldens --dir <empty directory>
   ```
4. Look at every changed image beside its old version. A change that the
   browser or renderer update does not explain is a regression: stop, report
   it and commit nothing.
5. Commit as a new `test(visual): ...` commit, never as an amendment of the
   catch-up commit, which is already on `ready`. Run the small review, then
   `scripts/verify.sh --changed` once. Report that the maintainer merges it
   and pushes again.

## Situations

Anything not listed is handled as monthly step 3 describes.

| Situation | Result |
|---|---|
| No branches and no open PRs | Re-resolve the lock files anyway |
| Branch changes only lock files | Nothing to take; the re-resolution covers it |
| Branch for a package the ledger holds | Skip; list under standing holds |
| Two branches change the same manifest line | Newer version wins |
| Branch change no longer applies cleanly | Make the version change by hand |
| Open PR with an artifact-error notice | Do the update by hand or hold it |
| Open PR with the `security` label, in the monthly form | Not taken; report it and point to the security form |
| Branch carries a commit by anyone but Renovate | Do not use it; report it |
| Update breaks a test | Fix or hold |
| Toolchain update brings new lints | Fix if the lint names the fix and behavior stays; else hold the toolchain |
| Major | Take it or leave it waiting, as "Majors" says |
| pnpm major | Stays held; every pnpm command runs on the pinned version |
| Node minor or patch | Take it; a Node major is handled as any major |
| Tauri, WebdriverIO or `windows-sys` update | It rides in the catch-up commit; build and drive the desktop shell |
| Renderer or Playwright update | Take it; report that the goldens form may be needed |
| `wasm-bindgen` moved in `Cargo.lock` | Full wasm build in step 7 |
| Requirement mirrored in `crates/release-gate` changed | Mirror it and refresh that lock |
| Platform crate Renovate never proposes moved in range | Accepted |
| API artifacts or catalogs differ | Diagnose; never regenerate |
| Security fix in the pnpm workspace under three days old | Exact-version `minimumReleaseAgeExclude` entry; removed at the next catch-up after it turns three days old |
| Ordinary pnpm update under three days old | Not taken, no exclude entry; reported as too young |
| A hold's "delete when" note names a version that now exists | Try the update once, as "Lifting a hold" says: take it if steps 5 to 9 pass, keep the hold otherwise |
| A hold whose note names a condition, not a version | List it as standing |
| Everything is held or waiting | No commit unless the ledger changed |
