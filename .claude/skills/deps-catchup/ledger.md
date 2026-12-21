# Dependency catch-up ledger

A catch-up reads this first and updates it last. The reason for each hold,
and its "delete when" note, are in the comment on its rule in
`.github/renovate.json5`.

## Holds

One row for each package a hold rule names. Run the commands from the
repository root. A bound is a tilde or exact requirement, or another range
that cannot reach the held version.

`SHELL` below stands for `--manifest-path shells/tauri/src-tauri/Cargo.toml`.

| Package | Held | Manifest line that carries the bound | Shows the resolved version |
|---|---|---|---|
| `tauri` (crate) | `<2.13` | `shells/tauri/src-tauri/Cargo.toml`: `tauri = { version = "~2.12.7", ... }`, under `[dependencies]` and `[dev-dependencies]` | `cargo tree --locked SHELL -i tauri --depth 0` |
| `@tauri-apps/api` | `<2.13` | `app/package.json`: `"@tauri-apps/api": "~2.12.5"` | `pnpm why -r @tauri-apps/api --depth 0` |
| `@tauri-apps/cli` | `<2.13` | `shells/tauri/package.json`: `"@tauri-apps/cli": "~2.12.6"` | `pnpm why -r @tauri-apps/cli --depth 0` |
| `tauri-build` | `<2.8` | `shells/tauri/src-tauri/Cargo.toml`: `tauri-build = { version = "~2.7.6", ... }` | `cargo tree --locked SHELL -i tauri-build --depth 0` |
| `tauri-plugin-dialog` | `<2.9` | `shells/tauri/src-tauri/Cargo.toml`: `tauri-plugin-dialog = "~2.8.4"` | `cargo tree --locked SHELL -i tauri-plugin-dialog --depth 0` |
| `@tauri-apps/plugin-dialog` | `<2.9` | `app/package.json`: `"@tauri-apps/plugin-dialog": "~2.8.4"` | `pnpm why -r @tauri-apps/plugin-dialog --depth 0` |
| `zip` (crate) | `<9.10` | Root `Cargo.toml` and `crates/release-gate/Cargo.toml`: `zip = { version = "~9.9.0", ... }` | `cargo tree --locked -i zip --depth 0`, again with `SHELL`, and in `crates/release-gate` after `scripts/release-gate.sh --extract` |
| `typescript` (site only) | `<7` | `site/package.json`: `"typescript": "^6.0.3"`, a caret that stops below 7 | `pnpm --dir site list typescript --depth 0` |
| `opentype.js` | `<2` | `app/package.json`: `"opentype.js": "1.3.4"` | `pnpm why -r opentype.js --depth 0` |
| `eslint-plugin-lingui` | `<0.17` | `app/package.json`: `"eslint-plugin-lingui": "0.16.0"` | `pnpm why -r eslint-plugin-lingui --depth 0` |
| `jsdom` | `<31.1` | `app/package.json`: `"jsdom": "~31.0.1"` | `pnpm why -r jsdom --depth 0` |
| `pnpm` | `<12` | `package.json`: `"packageManager": "pnpm@11.29.1"` (no lock entry) | `pnpm --version` |

The clipboard and opener plugins have tilde bounds too, on the crates and on
their npm twins. Keep each plugin crate on the same minor as its twin.

The `enabled: false` rules are not holds. The platform bindings move inside
their ranges, and `crates/release-gate` is handled by the catch-up itself.
`libm` is not proposed either: the exact requirement `libm = "=0.2.16"` in
the root `Cargo.toml` keeps the re-resolution from moving it, and a bump is a
kernel change of its own, never part of a catch-up. If a `renovate/*` branch
ever changes that line, skip the change and report it.
`cargo tree --locked -i libm --depth 0` shows the resolved version.

## Lock pins

Transitive packages pinned in a lock file with no manifest line: the command
that reapplies the pin, the reason and a "delete when" note.

None.

## Waiting

Majors and other updates left for a person, with what each needs.

None.
