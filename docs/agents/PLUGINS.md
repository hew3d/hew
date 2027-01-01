# Hew — Plugins

The normative reference for Hew's plugin system, from the plugin's side:
the manifest a plugin ships, the permissions it asks for, and (as later
parts land) how it runs, what it contributes, and how it is installed.
The bus every plugin talks over is specified in
[HEW_API.md](HEW_API.md); this document only adds what is particular to
plugins. Code comments cite invariants here as "PLUGINS.md invariant N".

Status: the manifest parser (`crates/plugin-manifest`), grant
enforcement in the dispatcher (HEW_API.md §10), plugin-provided commands
with forwarding (below, and HEW_API.md §10.2), and compounds with
coalescing and compare-and-swap (below, and HEW_API.md §6.1, §6.5) are
implemented. A person can install, switch off, roll back, and remove a
plugin in Library > Plugins, from a file or from the Hew plugin list (see
"Installing"). A plugin that is turned on runs
in a sandbox in each document window (see "How a plugin runs"). A command forwarded to a
plugin that is not running is answered `plugin_unavailable`, and the
compound opened for a mutating one is aborted at once.

## Invariants

These hold for every plugin. The numbers are stable; code cites them.
Where an invariant depends on a part that has not landed yet, it says
so.

1. **No plugin code runs in Hew's process, page, or main thread.** A
   plugin's logic runs in a dedicated Worker inside a sandboxed frame
   with an opaque origin. Surface frames are the one place plugin code
   shares the page's thread. External programs are connected apps, not
   plugins. (Lands with the realm.)
2. **Every document effect is a bus envelope.** A plugin has no other
   channel to the document; stateful UI effects (selection, overlays,
   toasts, windows) are bus commands too. Tool event streams, list
   models, and the surface message pipe are port messages, not
   envelopes.
3. **Grants are enforced at the dispatcher, statically, inside
   transactions.** The dispatcher's grant checks and the transaction
   executor's static pass are the only enforcement points for the bus. A
   permission the manifest does not declare is a `-32001` refusal, never
   a UI-only gate. (Implemented.)
4. **One plugin command is one undo entry.** The host opens a compound
   around every forwarded mutating call; whatever the plugin commits
   while serving it becomes one entry, and nothing else commits until it
   ends: the app refuses the user's edits and queues every other
   client's frames meanwhile. (Implemented; see "Compounds".)
5. **A plugin's identity rides every envelope.** Its connection carries
   the identity `plugin:<id>`, which history records as the origin of
   its changes. (Implemented for the connection; the Changes panel shows
   it later.)
6. **The manifest is the complete description of a plugin's reach.**
   Everything a plugin can contribute or call follows from the manifest
   plus the registry, before the plugin runs.
7. **Declarative before hosted.** A slot takes hosted content only where
   it says so; a declarative contribution always renders with Hew's own
   components.
8. **Headless parity.** Every live-only command refuses typed
   (`host_capability_missing`) on headless hosts, as `hew.view.camera`
   does.
9. **Deterministic registry order.** Commands, Hew's own and every
   plugin's alike, list in name order in one registry, and
   `hew.meta.capabilities` output is a pure function of the registry and
   the grant. (Implemented.)
10. **Crash containment.** A background that throws, hangs, times out, or
    is killed produces a typed error on its in-flight requests, a notice,
    and no other effect. (Lands with the realm.)
11. **No permission gives a plugin the network.** A `network:` line is
    refused when a package is staged, and `hew.net.fetch` does not exist.
    A plugin's background has no way out on any engine measured. A
    plugin's window is a web page, and its script can make some engines
    contact a host of its choosing in ways Hew cannot stop from inside
    the page; "What a window can still reach" says which engines, how
    much can leave, and what was not measured. The one thing meant to
    leave is an address the person reads in full and opens
    (`hew.ui.open_url`).
12. **An API major stays served for two years after its successor**,
    through an adapter.
13. **Compute-then-commit is the default write pattern.** A plugin reads,
    computes, and commits one envelope with `expect_generation` set to the
    generation it read (HEW_API.md §6.5), so it never writes on a stale
    model and never holds the document. Compounds are for commands whose
    later writes depend on earlier results, and are the exception.
    (Implemented.)

## Manifest

A plugin is a package with one manifest at its root, `hew-plugin.json`:
JSON, UTF-8, no comments. Every host reads it through the same function,
`plugin_manifest::parse`, in `crates/plugin-manifest` (pure: `serde` and
`semver`, no I/O). Unknown keys are refused anywhere in the manifest, so a typo cannot
silently drop a field. Keys that name something Hew has not built are
refused too, as `manifest_unknown_field`, when a package or a changed
developer folder is checked (`check_acted_on` in
`crates/plugin-host/src/package.rs`): `contributes.tools`, `hud`,
`panels`, `viewportSurfaces`, `dialogSlots`, `settings` and `presave`,
`data.migrate`, and the activation `on_document_has_namespace`. An
empty value (`null`, `false`, `[]`, `{}`) passes. A name that parsed
and did nothing could not later be given a meaning without changing
what old packages do. A plugin installed by an earlier build whose
manifest holds one of these stays installed, runs, and can roll back;
the line is ignored, and its next update goes through the check.

```json
{
  "manifest": 1,
  "id": "com.tinyworkshop.opencutlist",
  "name": "OpenCutList",
  "version": "1.0.0",
  "description": "Cut lists, cutting diagrams, labels, and estimates.",
  "author": { "name": "Tiny Workshop Design", "url": "https://example.com" },
  "license": "GPL-3.0-only",
  "homepage": "https://example.com/opencutlist",
  "source": "https://github.com/example/opencutlist-hew",
  "hew": ">=1.4.0",
  "api": 1,
  "main": "dist/background.js",
  "icon": "icon.svg",
  "requires": [],
  "permissions": ["model.read", "model.write", "attributes.write", "view", "files", "clipboard"],
  "optionalPermissions": ["documents.save"],
  "activation": ["on_command", "on_surface_open"],
  "data": { "version": 2 },
  "locales": { "default": "en", "catalogs": "locales/" },
  "agent": { "notes": "agent-notes.md" },
  "contributes": { "commands": [] }
}
```

| Field | Rule |
|---|---|
| `manifest` | integer, required, must be `1` |
| `id` | required; the plugin id: lowercase reverse-DNS, `label ("." label)+`, each label `[a-z0-9][a-z0-9-]*` of 1 to 63 characters, at most 128 in all. An id whose first label is `hew` is reserved (`org.hew3d.*` is not), and so is one whose first label is a Windows device name (`con`, `prn`, `aux`, `nul`, `com0`..`com9`, `lpt0`..`lpt9`; `device_plugin_id`), because the id is a folder name; a later label such as `example.con` is fine. An id that a later rule change makes invalid keeps its files on disk and has to be removed by hand (known residual) |
| `name` | required; 1 to 64 characters. Like every user-visible string in the manifest it may be a plain string, a per-locale object `{ "en": "...", "ja": "..." }` (at least one locale, every text 1 to 64 characters), or a catalog key `{ "$t": "key" }` |
| `version` | required; semver 2.0.0 |
| `description` | optional localizable string |
| `author` | optional `{ name, url? }` |
| `license`, `homepage`, `source` | optional strings |
| `hew` | optional semver range: the minimum app version, for features the API cannot express. A preview build of X.Y.Z counts as X.Y.Z (below) |
| `api` | required; the protocol major the plugin speaks: `1` |
| `main` | required; the background script, a package path. A package path is non-empty and relative, uses forward slashes, has no `..` segment, has no `:` in its first segment (so no drive letter or scheme), and, for a file, does not end in `/` |
| `icon` | optional package path to a file |
| `requires` | optional `[{ id, range }]`: other plugins, each id following the plugin id grammar, and the semver range of each |
| `permissions` | optional array of permission strings (below), granted at install |
| `optionalPermissions` | optional array, same vocabulary, granted later at the user's say; never pre-granted |
| `activation` | optional; when the background starts: any of `on_command`, `on_tool`, `on_surface_open`, `on_event`, `on_startup`. Default: every one but `on_startup`. `on_startup` requires `activationReason`. `on_tool` is accepted and starts nothing: there are no plugin tools yet |
| `activationReason` | optional localizable string shown on the consent sheet |
| `data` | optional `{ version }`: `version` (default 1) is recorded with the install. Hew does not migrate data, and `migrate` is refused |
| `locales` | optional `{ default, catalogs }`: `default` is a language tag and `catalogs` is a package path to a directory (it may end in `/`) that holds one `<tag>.json` per language. See "Languages" |
| `agent` | optional `{ notes }`: a package path to a markdown file of at most 4 KiB, shown to agents as untrusted plugin text |
| `contributes` | optional; `commands`, `events`, `actions`, `toolbars`, `menus`, `windows`, `exportFormats`, `importFormats`, `printPages` and `sheets` are validated now. `presave: true` and every other member are refused; `presave: false` passes and does nothing |
| `contributes.events` | optional; 1 to 32 distinct event names from the table in "Events" (`document_changed`, `selection_changed`, ...): the events that start the plugin when `activation` includes `on_event` (see "How a plugin runs"). An unknown, repeated or surplus name makes the file `manifest_malformed`, as an unknown activation value does |

**The `hew` range and preview builds.** The range is checked against the
running app's version, which a release build takes from its tag (the
desktop shell and the web app built for a tag are both stamped with it,
so a `1.5.0-pre.2` build reports `1.5.0-pre.2`, not the version last
released). A build that is not made from a tag, such as a local
`pnpm --dir shells/tauri dev`, derives its version from git: the nearest
tag, the number of commits since it and the commit. A preview build `N`
commits after `vX.Y.Z-pre.L` reports `X.Y.Z-pre.L.dev.N.g<sha>`
(`1.6.0-pre.4.dev.1.gf21768dd`), so it already counts as the X.Y.Z it
leads to and a plugin that names that range needs no setup. When a
release tag gives the higher version, a preview build reports what a
non-preview build always does, `X.(Y+1).0-dev.N.g<sha>`: the next minor
after the last release. Do not set `HEW_RELEASE_VERSION` for a local
build. If you exported it to test a plugin against a newer range, unset
it: it still overrides the derived version. A leftover
`HEW_DERIVED_VERSION` also wins, silently, so unset that too. A build that cannot read the
tags (no git, a shallow clone, a source archive) reports the version in
the source tree, which is the last release's. The check is made in one place, `plugin_host::hew_version_ok`,
and every install, update, rollback and listing goes through it. Under
strict semver no pre-release satisfies `>=1.5.0`, which would leave no
plugin able to target the build that first carries an API, so a preview
build of X.Y.Z counts as X.Y.Z: the running version is compared with its
pre-release and build metadata stripped. `1.5.0-pre.2` satisfies
`>=1.5.0` and `^1.5`; it does not satisfy `>=1.5.1` or `<1.5.0`; `1.4.0`
does not satisfy `>=1.5.0`. A plugin that needs a feature first shipped
in a preview build of X.Y.Z writes `"hew": ">=X.Y.Z"`; it then also runs
on the release of X.Y.Z and later. A range that names a pre-release
of the running release itself (`>=1.5.0-pre.3`) is honored as written:
`1.5.0-pre.2` does not satisfy it, `1.5.0-pre.3` and `1.5.0` do. A refusal shows the
full real version: "This plugin needs Hew >=1.5.0, and this is Hew
1.4.0."

A contributed command is `{ id, class, summary, label?, permission?,
timeout_ms?, concurrency?, params?, result?, refusals? }`: `class` is
`read_only` or `mutating`; `timeout_ms` defaults to 50000;
`concurrency` is `parallel` (the default) or `serial`; `params` and
`result` are JSON Schemas whose root is `"type": "object"` with
`"additionalProperties": false` (each defaults to the empty closed
object); `permission` is one of `model.read`, `model.write`,
`attributes.write`, `view`, `files`, `clipboard`, `library`, the
permission a caller needs. A plugin command cannot demand a documents or
network permission of its callers.

### Actions, toolbars, menus, windows, formats, print pages and sheets

`menus` is an object; the other seven are lists of objects. An absent key
is empty, `null` is refused, and so is any key not listed here (a `?`
marks an optional one). An id is `[a-z0-9][a-z0-9-]{0,63}` and is unique
within its own list. A text is a string, a per-locale object or a catalog
key `{ "$t": key }`, and so is a command's `label`. A string or a
per-locale text is 1 to 64 characters for a label or title and 1 to 200
for a description, in every language. A catalog key is not measured in
the manifest: the text it resolves to is cut to the same length when it
is shown. "Languages" says which text a person sees. A local command id
is the `id` of an entry in `contributes.commands`.

| Point | Shape |
|---|---|
| `actions` (at most 128) | `{ id, label, description?, icon?, command, args?, when? }`. `icon` is a package path ending in `.svg`, or `{ light, dark }` of two. `command` is a local command id, `ui.open:<window id>` for a declared window, or `tool.activate:<tool id>` or `tool.toggle:<tool id>` (the tool id is checked for form only). `args` is an object, default `{}`: the command's params, or the window's. `when` is a clause of at most 512 bytes; the cases it follows are `crates/plugin-manifest/tests/golden/when-cases.json`. The parser refuses a clause that breaks the grammar or compares unlike types, and never evaluates one; the app does. There is no `shortcut` |
| `toolbars` (at most 16) | `{ id, label, items }`: 0 to 32 items, each a declared action id or `tool:<tool id>`. No separators |
| `menus` | root name to a list of at most 64 entries. The roots are `file`, `edit`, `object`, `view`, `draw`, `tools`, `camera`, `window`, `help`, `plugin`, `context`, `dock`, `shop.document` and `shop.settings`. An entry is a declared action id, `tool:<tool id>`, `"-"` for a separator, or `{ submenu, items }`, one level deep, with at most 64 items. No list starts or ends with a separator or holds two in a row |
| `windows` (at most 16) | `{ id, title, html, min?, default? }`: `html` is a package path; `min` and `default` are `[width, height]`, each side 48 to 4096, and `default` is at least `min` on each side. A window opens at `default`, or at 480 by 360 raised to `min` |
| `exportFormats` (at most 32) | `{ id, label, extension, command? }`: `extension` is `[a-z0-9]{1,8}`; `command` is a local command id |
| `importFormats` (at most 32) | `{ id, label, extensions, command? }`: 1 to 8 extensions, none repeated, each as above |
| `printPages` (at most 8) | `{ id, label, count, page, area?, orientation?, options? }`: a set of pages in the Print dialog. `count` and `page` are local command ids. `area` is `"drawing"` (the default) or `"paper"`. `orientation` is `"portrait"` or `"landscape"` and is legal only with `"area": "paper"`. `options` is at most 8 option fields, their ids unique within the set. See "Print pages" |
| `sheets` (at most 8) | `{ id, title, rows, onRow? }`: a list in Shop Mode. `rows` and `onRow` are local command ids. See "Shop Mode sheets" |

An option field is `{ id, kind, label, default?, min?, max?, step?,
choices? }`. It is a shape of its own and not the field `hew.ui.ask`
takes: its label and its choice labels can be translated, and the value
Hew saves and sends is the same in every language.

| `kind` | Value sent to the plugin | `default` | Other keys |
|---|---|---|---|
| `check` | boolean | a boolean; `false` when absent | none |
| `text` | string of at most 1,024 characters | a string of at most 1,024 characters | none |
| `number` | number | a finite number within `min` and `max` | `min`, `max`, `step` |
| `length` | number, in meters | as `number`, in meters | `min`, `max` in meters, `step` |
| `select` | the chosen choice's `value` | one of the `value`s | `choices`, required: 1 to 32 of `{ value, label, limits? }`, each `value` 1 to 64 characters and listed once |

`step` is greater than zero and `min` is not greater than `max`. `min`,
`max` and `step` on a `check`, `text` or `select`, and `choices` on
anything but a `select`, are refused.

A choice's `limits` is an object that maps the id of another option of
the same set to `{ min?, max? }`. The target is a `number` or `length`
option. An entry has `min`, `max` or both, each a finite number inside
the target's own `min` and `max` where the target declares them, and
with the entry's bounds in place of the target's, `min` is not greater
than `max`. A limit on a `length` is in meters. Only one `select` of a
set may limit a given option; any number of its choices may. "Print
pages" says what a limit does while the choice is selected.

No format may name the extension of a program: `exe bat cmd com scr msi
msp ps1 psm1 sh bash zsh app command jar vbs vbe js jse wsf wsh hta pif cpl
msc reg scf url lnk dll dylib so terminal tool pkg desktop`.

Two things a manifest written from an older description gets wrong. A
window has no `popout`, `multi` or `webgl` key; each is refused as an
unknown key. And the two id forms differ: an action, toolbar, window,
format, print page, option or sheet id may hold hyphens and no dots
(`open-cutlist`), while a command id is dotted parts of lowercase letters,
digits and underscores with no hyphens (`parts.export_csv`).

A manifest that fails any of these checks is not loaded. Library > Plugins
lists the plugin as one Hew cannot read, with the reason, and
`hew.plugin.list` reports the state `unreadable`. Installing a corrected
package over it works and keeps the plugin's saved data.

### Validation order

`parse` checks in this order and reports the first failure, so a file
with several defects always reports the same one:

1. The JSON and its shape. Unknown keys are `manifest_unknown_field`;
   anything else unreadable (bad JSON, a wrong type, a bad semver string,
   an empty locale object) is `manifest_malformed`, even when a value
   happens to contain the words "unknown field".
2. `manifest` is 1, else `manifest_version_unsupported`.
3. `api` is 1, else `api_unsupported`.
4. `id`: `invalid_plugin_id`, `reserved_plugin_id` for a `hew` id, or
   `device_plugin_id` for a Windows device name as the first label.
5. `name` length, else `name_too_long`.
6. `main` is present and non-empty (`manifest_no_entry`); then `main`,
   `icon`, `locales.catalogs`, and `agent.notes` are package paths, else
   `manifest_invalid_path`.
7. Every permission, `permissions` then `optionalPermissions`:
   `unknown_permission` or `permission_too_broad`; then a name that
   appears twice across both lists is `duplicate_permission`.
8. `on_startup` without `activationReason`: `activation_reason_required`.
9. `contributes.commands`: every `id` matches `label ("." label)*` with
   label `[a-z0-9_]+`, else `invalid_command_id`; then a repeated id is
   `duplicate_command`; then more than 256 commands is
   `too_many_commands`; then, command by command, the `params` and
   `result` schema roots (`invalid_schema`), the `permission`
   (`unknown_permission`), and each refusal name, which must match
   `[a-z][a-z0-9_]*` (`invalid_command_id`).
10. `requires`, entry by entry: the id grammar (`invalid_plugin_id`, or
    `reserved_plugin_id` for a `hew` id, or `device_plugin_id` for a
    Windows device name as the first label); then a repeated id is
    `duplicate_requirement`; then the plugin's own id is
    `self_requirement`.
11. Nothing is checked here: a command's `label` may be a `$t` key.

In the lists of steps 12, 13 and 15 to 19, every id is checked first
(`invalid_contribution_id`), then repeats (`duplicate_contribution`),
then the count (`too_many_contributions`), then each entry in turn. A
text that is a `$t` key passes (its length is judged after the plugin's
catalog resolves it); any other text is checked for its length
(`text_too_long`). A `tool:` item is checked for the form of its
tool id (`invalid_contribution_id`); any other item must be a declared
action (`unknown_item`).

12. `actions`: `label`, `description`, `icon` (`manifest_invalid_path`,
    then `icon_not_svg`; `light` before `dark`), `command`
    (`unknown_target`, or `invalid_contribution_id` for a tool id),
    `when` (`when_invalid`).
13. `toolbars`: `label`, the item count (`too_many_contributions`), each
    item.
14. `menus`: every root name in key order (`unknown_menu_root`); then,
    root by root, the entry count, each entry (for a submenu its label,
    item count, items, then separators), then the root list's separators
    (`menu_separator_misplaced`).
15. `windows`: `title`, `html` (`manifest_invalid_path`), `min`,
    `default`, then `default` against `min` (`window_size_invalid`).
16. `exportFormats`: `label`, `extension` (`invalid_extension`, then
    `executable_extension`), `command` (`unknown_target`).
17. `importFormats`: as step 16, with the number of extensions and then
    repeats (`invalid_extension`) checked before the extensions, each in
    turn.
18. `printPages`: `label`, `count` and `page` (`unknown_target`), then
    `orientation`, which needs `"area": "paper"` (`manifest_malformed`
    on a set whose area is `drawing`, stated or by default), then
    the set's options: their ids, repeats and count as for any list
    (more than 8 is `too_many_contributions`), then option by option the
    `label` and what fits the `kind`. A choice `value` outside 1 to 64
    characters is `text_too_long`. A `default` that does not fit, `min`
    above `max`, a `step` of zero or less, a range key or `choices` on a
    kind that takes none, a `select` with no choice or more than 32, and
    a repeated choice `value` are all `manifest_malformed`. Then, once
    every option of the set has passed, the `limits` of its choices,
    entry by entry: the target is an option of the same set; it is a
    `number` or `length`; the entry has `min` or `max`; each bound is
    finite and inside the target's own `min` and `max`; the bounds
    leave `min` not greater than `max`; no other `select` of the set
    limits the same target. Each is `manifest_malformed`. An
    `orientation` other than `"portrait"` or `"landscape"`, a `limits`
    or one of its entries that is not an object, and a target named
    twice in one `limits` are step 1's `manifest_malformed`; a key
    other than `min` and `max` in an entry is step 1's
    `manifest_unknown_field`.
19. `sheets`: `title`, `rows`, `onRow` (`unknown_target`).

No check looks at the class of a command that `printPages` or `sheets`
names. Hew refuses to call one that is not `read_only` when the time
comes ("Print pages").

Every error name above comes with a one-sentence explanation a person
can act on (`ManifestError::explanation`).

## Commands

A plugin contributes bus commands in `contributes.commands` (the entry's
fields are under "Manifest" above). Each becomes the registry command
`<plugin-id>.<id>`, callable by any connection whose grant holds its
`permission`, including other plugins and agents over MCP. The dispatcher
never runs it: it checks the call and forwards it to the plugin, then
checks and shapes the plugin's answer (HEW_API.md §10.2).

| Manifest | Registry |
|---|---|
| `"class": "read_only"` | class `read_only`; changes nothing |
| `"class": "mutating"` | class `solitary`; can change the document; never inside a transaction with anything else |
| `permission` absent | `model.read` for a read-only command, `model.write` for a mutating one |
| `timeout_ms` | the forwarding host's deadline; a value above 50000 is clamped to 50000, not refused |
| `label` | the undo label, in the plugin's English or default text: the `en` text of a per-locale label, else its first locale's; for a catalog key, the message in the `en` catalog, else in the default catalog, else the command's full name. See "Languages" |
| `refusals` | listed as declared; on the wire a refusal is named `<plugin-id>.<name>` |

Registration is atomic: if any command of a plugin is refused, none of
them is added. The registry refuses a plugin id outside the grammar or
reserved, a command id outside the command id grammar, or a refusal name
outside `[a-z][a-z0-9_]*` (`name_outside_plugin_namespace`), a name that
is already registered
(`duplicate_command`), more than 256 commands (`too_many_commands`), and
a schema the dispatcher cannot enforce (`invalid_schema`). A
`permission` a command may not demand (a documents or network
permission, or one that is not a permission at all), which only a
declaration that skipped `plugin_manifest::parse` can carry, is not
refused: it fails closed to `first_party`, so only Hew's own connections
can call that command.

**Schemas.** `params` and `result` are checked by a deliberately small
JSON Schema subset: the dispatcher checks params before forwarding and
the plugin's result after it answers, and refuses at registration any
schema that uses something else, so a declared schema always means what
the check does. The root must be `"type": "object"` with
`"additionalProperties": false`. The keywords:

| Keyword | Meaning |
|---|---|
| `type` | one of `object`, `array`, `string`, `number`, `integer`, `boolean`, `null`, or an array of them; `integer` is a number with no fractional part |
| `properties`, `required`, `additionalProperties` | `additionalProperties` is `false` or a schema |
| `items` | one schema, for every element |
| `enum`, `const` | numbers compare by exact value (`1` equals `1.0`, also above 2^53) |
| `minimum`, `maximum` | inclusive, compared exactly |
| `minLength`, `maxLength` | in characters; the count may be written `2` or `2.0` |
| `minItems`, `maxItems` | |
| `oneOf`, `anyOf` | `oneOf` needs exactly one match |
| `description`, `title`, `default`, `examples`, `$schema`, `$comment` | accepted and ignored |

Anything else, `$ref` and `format` included, is `invalid_schema`. A
mismatch reports the first failure, depth-first, with a JSON pointer into
the value (the root is written `/`). Within an object, members are
checked alphabetically by key, not in the order `properties` lists them,
then `required`, then members `properties` does not name; so when
several members are wrong, the one named is the first by key: `/a: expected number, found
string`, `/: missing required property "a"`, `/: property "x" is not
allowed`, `/v: not one of the allowed values`, `below minimum <n>`,
`above maximum <n>`, `shorter than <n>`, `longer than <n>`, `fewer than
<n> items`, `more than <n> items`, `matches none of oneOf`, `matches more
than one of oneOf`, `matches none of anyOf`. Bad params are the caller's
`-32602`; a bad result is the plugin's `-32003` `plugin_bad_result`, with
the raw result in `data.raw`.

**Refusals.** A plugin refuses with `{name, explanation, detail}`, `name`
being one of its declared refusals; the caller sees `-32000` with the
refusal named `<plugin-id>.<name>` and the plugin's own explanation, so
a plugin's refusal can never pass for one of Hew's.

**A read-only command cannot change the model.** While a plugin has a
`read_only` command running and no `mutating` command running, every call
it makes that would change the document is refused `-32001` with
`{refusal: "read_only_forward"}`. That holds for the command's own handler
and for anything else the plugin does meanwhile: a timer, an event
listener, a window handler. Catch the refusal and try again once the
command has ended, or make the change inside a `mutating` command; a
handler that lets the refusal escape fails its command. While one of the
plugin's `mutating` commands runs, writes are allowed and join that
command's undo entry. Saving, exporting and changing the selection or the
view are not model changes and are not refused.

**MCP.** `hew-cli mcp`'s `hew_query` tool admits every command that does
not change the document: the commands whose class is `read_only` (a
plugin's `read_only` commands included), plus `hew.view.snapshot`,
`hew.view.line_drawing`, and `hew.history.status` by name, minus any
command that mutates the document (`hew.library.save`). View and
selection state commands in that class (`hew.view.hide`/`show`/
`show_all`/`isolate`/`zoom_to`, `hew.selection.set`) change what is
hidden, framed, or selected, not the geometry, and are admitted. Anything else,
and any unknown method, is refused; `hew_transact` runs the rest. A raw
socket client that sends `path` with a snapshot or line drawing gets
`host_capability_missing`; `hew-cli dispatch hew.view.snapshot
'{"path":…}' --live` strips it, asks the app for the bytes once, and
writes the file.

## Compounds

A mutating command runs inside a **compound**: a bracket the host opens
on the document before routing the call to the plugin, and closes when
the plugin answers (HEW_API.md §6.1). What a handler can rely on:

- **One undo entry.** Every envelope the plugin sends while serving the
  command commits as part of the compound; when the handler returns, all
  of it is one entry in the user's history, labeled with the command's
  `label` (else the `label` of the handler's first transaction that has
  one, as `hew.commit(fn, { label })` gives, else the command's name) and
  attributed to the plugin (`plugin:<id>`). A
  handler that commits nothing adds no entry.
- **Nobody else writes meanwhile.** While the compound is open the user's
  edits are refused, and every other client's frames (socket clients,
  connected apps, other plugins) wait in order until it closes. The
  plugin's own envelopes run because the host stamps them with the
  forward they serve; one stamped for any other forward waits, or is
  refused `-32000` `document_busy` if it reaches the dispatcher. Opening,
  creating, reverting, or closing a document is refused `document_busy`
  from anyone while a compound is open, and so is saving (`hew.doc.save`,
  a copy included), since a save would write the compound's half-made
  changes.
- **Abort puts everything back.** A refusal, a timeout, a crash, or the
  user's Cancel aborts the compound: the document returns to exactly what
  it was before the command began, view state included (hidden nodes,
  tag visibility, Scenes), and the history has no trace of it. The epoch
  (HEW_API.md §7) still moves on, so a reader keyed on it sees the
  change.
- **Nested commands nest.** A handler that calls another plugin's
  mutating command (or its own) opens an inner compound; the inner
  command's writes land in it, and it closes into one child of the
  outer. Only the innermost command's envelopes run while it is open.
  An inner command still running when its outer command ends (the
  handler answered without waiting for it, or the outer was cancelled,
  ran out of time, or its plugin stopped) is ended first: its caller is
  answered `plugin_command_cancelled`, its plugin is sent the cancel, and
  its compound is aborted. Then the outer one commits or aborts. Await
  every command a handler calls.
- **A call made for a command that has ended is refused.** A bus call
  that names a forward that was answered, cancelled, or ended under its
  outer command is answered `-32000` `forward_ended` and nothing runs;
  it never lands as a write of its own. A handler that carries on after
  its `ctx.signal` aborts gets this refusal, and its failure from then on
  is not reported (the caller was already answered).
- **What undo does not reverse.** Undoing the entry reverses every
  undoable change in it. Registry writes that record no undo entry
  anywhere (HEW_API.md §6.4) keep that contract inside a compound:
  `hew.material.create`, `hew.tag.create`, `hew.tag.set_visible`,
  `hew.scenes.*`, and a Library material insert stay after the entry is
  undone. An abort, unlike undo, does take them back.
- **The 50-second ceiling.** A command's `timeout_ms` is clamped to
  1000 .. 50000 (50000 when it declares none), counted from the moment
  its plugin is handed the call ("Limits" below). A command that runs out
  of time is answered `-32003` with `reason: "timeout"`, its compound
  aborted, and its plugin stopped. Longer work runs as a job
  that answers the command at once.
- **Cancel.** While the command runs the app shows a notice naming the
  command (by its label, else the plugin) with Cancel. Cancel aborts the
  compound and answers the caller `-32000` `plugin_command_cancelled`.

**Recording.** A session recording (docs/dev/DIAGNOSTICS.md) holds a
compound as one `plugin_compound` call carrying what the handler sent;
the forwarded call itself is not recorded, and an aborted compound
records nothing. Replay re-creates the compound without the plugin, as
one entry with the same label and origin.

Prefer compute-then-commit (invariant 13): read, compute, and commit one
`hew.doc.transact` with `expect_generation`; a `generation_moved` refusal
means read again and recompute. Use `coalesce` to fold a run of small
edits (field edits in a list, say) into one undo step without holding
the document between them.

## Events

A plugin hears about the document by subscribing:
`hew.event.subscribe {"events": ["document_changed", ...]}` (HEW_API.md
§4.5). Each event comes as a notification, a frame with no `id` whose
method is `hew.event.<name>`. A name the plugin's grant cannot receive
comes back in `denied` instead of failing the call, and the grant is
checked again on every delivery, so a permission withdrawn later stops
the events without a reconnect.

| Event | Needs | What it carries |
|---|---|---|
| `document_changed` | `model.read` | the history clock (`generation`, `epoch`), who made the change (`origin`), its `label`, its `kind` (`commit`, `undo`, `redo`, `abort`, `reset`), and `changes` |
| `context_changed` | `model.read` | the editing context stack and the in-context `fallback` entries, as `hew.query.context` |
| `scenes_changed` | `model.read` | every Scene, as `hew.scenes.list`, and the active one |
| `units_changed` | `model.read` | the display length format |
| `document_will_save`, `document_saved`, `document_opened`, `document_closed` | `model.read` | the document's id and title, the format of a save, and its path only with `documents.save` |
| `selection_changed`, `tool_changed` | `view` | the selection, as `hew.selection.get` answers it; the active tool's name (desktop app; see "Selection and view state") |
| `plugin_state` | nothing | a plugin loaded, unloaded, crashed, or had its grant changed |

Every event names its `document`. A plugin bound to one document hears
only about that one.

**Starting on an event.** A plugin that lists events in
`contributes.events` and has `on_event` in `activation` is started by
the first of them, and is handed that event (and any that came while it
started) as soon as it has started. Its connection is already subscribed
to those of its events its grant receives, so `hew.events.on` for one of
them hears every one from the first; subscribing again is harmless. An
event its grant cannot receive does not start it. See "How a plugin
runs".

**Change sets.** `changes` lists public ids: `added` (created or
placed), `removed` (deleted, consumed by a boolean, exploded), and
`modified` (anything else the change touched), plus `attrs`, the
`{id, ns}` pairs whose attribute dictionaries changed. An undo's lists
are the undo's own: what it brought back is `added`. A transaction, or a
whole plugin command with everything it committed, is one event, sent
when it ends; an aborted one is a single `abort` event. An event a
request causes arrives after that request's reply. When
`full` is `true` the lists are empty and anything may have changed (an
import, a rescale, an aborted command, a document replaced): re-read
what you cache. More than 64 changes between two deliveries also arrive
as one `full` event.

**Catching up.** A plugin that keeps a cache keyed on the history
`generation` asks `hew.query.changes_since {"generation": n}` for
everything since: the union of the change sets, or `full` when the
history no longer reaches back that far. Writes that record no undo
entry (Scenes, tag visibility, palette additions) move neither the
generation nor the epoch and appear in no change set; their own events
(`scenes_changed`) carry them.

## Selection and view state

A plugin holding `view` reads and changes what the person sees
(HEW_API.md §7.3): `hew.selection.get`, `set`, and `clear` for the
selection; `hew.view.hide`, `show`, `show_all`, and `hidden` for hidden
objects, groups, and instances; `hew.view.isolate` and
`clear_isolation` for isolation; `hew.view.zoom_to` to frame entities.
None of them is an edit: they record no undo entry and move neither the
generation nor the epoch, and a transaction that aborts takes back what
they did. So does an aborted plugin command, except for the camera:
framing it moved stays. Subscribe to `selection_changed` to follow the selection and
`tool_changed` to follow the active tool.

- **The selection is ordered.** `ids[0]` is the primary pick. `set`
  combines with what is selected by `mode`: `replace` (the default),
  `add`, `subtract`, or `toggle`, the same rules as the Select tool's
  modifier keys. It holds objects, groups, instances, and sketches, or a
  single guide, or a single annotation.
- **Hidden things cannot be selected.** Naming one refuses
  `selection_target_not_visible`, with the id in `detail`. Show it first
  (`hew.view.show`), or name something else.
- **A drafting selection reads as empty.** While the person has units of
  a drawing selected (lines and regions drawn on a plane before they
  became a sketch), `hew.selection.get` answers no ids, and
  `selection_changed` reports an empty selection.
- **Hiding is saved with the document.** It is the Outliner's eye: a hide
  persists in the file, though it never enters the undo history and
  produces no `document_changed`.
- **Desktop only for now.** The selection, isolation, and framing take
  effect in the desktop app; the browser and Shop Mode do not carry them
  out yet. `hide`, `show`, `show_all`, and `hidden` change and read the
  document itself.

## Entering a node for editing

A plugin holding `view` can put the person inside a node, the way a
double click in Hew's own Outliner does: `hew.view.enter {id}` for a
world object, group, or instance, or `hew.view.enter {path}` for a node
reached through instances (HEW_API.md §6.3). The window opens group and
component sessions level by level, falls back to the in-context entry for
an instance a session cannot take (unevenly scaled, or placed in a group
elsewhere; a mirrored instance opens a session like any other), and selects the target. `hew.view.exit` steps out one
level and `hew.view.exit_all` all the way. This is not `hew.context.enter`,
which stays balanced inside a transaction and scopes a plugin's own
edits; the frame `hew.view.enter` opens is the person's.

The recipe for an outliner panel:

1. On a row's double click, call `hew.view.enter` with the row's id, or
   with its occurrence path when the row is a part inside an instance. The
   answer is `{}`; do not read the result for what opened. If the window
   declines the entry, the answer is a refusal (`gesture_in_progress`,
   `nested_component_in_context`, `locked_node`, or `enter_refused`) and the
   window is where it was.
2. Listen for `context_changed`. Its `stack` lists the open group and
   component frames, outermost first, and `fallback` lists the in-context
   entries (`{kind: "object" | "instance", id}`) inside the innermost frame.
   Draw the breadcrumb from `stack` followed by `fallback`.
3. Call `hew.query.context` for the same two lists on startup, or after a
   refusal. A refused entry leaves the context as it was. A refused path may
   still send `context_changed` for the frames it opened and then took back,
   so draw from the latest event, which shows where the window is.
4. Handle `gesture_in_progress`: a tool gesture (a Move drag) is under way,
   and the call changes nothing. Try again when it ends. `hew.query.context`
   reports `armed`.

Each step the window takes is reported as it happens: entering through N
session frames sends N `context_changed` events, one per frame, and
`hew.view.exit_all` sends one per frame it closes. Every event carries the
whole `stack` and `fallback`, so draw from the latest one and do not count
events. `hew.view.exit` at the top level (no frame and no in-context
entry open) refuses `nothing_to_exit`; `hew.view.exit_all` there answers
`{}` and sends no event.

What a plugin can rely on: the call answers after the window has acted. A
node whose definition nests other groups or components, placed unevenly
scaled or inside a group, cannot be entered; the answer is the refusal
`nested_component_in_context`, and the person sees a message saying so. Any
other entry the window declines answers `enter_refused`, with the reason in
`detail.code`. In both cases the window is where it was: steps of a path
taken before the declined one are taken back. The limit that stays: the
window's Redo then holds the step that was taken back, ahead of any redo
history the person had before the call. If the window could not be put back,
`detail.restored` is `false`; call `hew.query.context` to see where it is.

Calls are solitary: a multi-command transaction carrying one is refused
`-32602`.

## Reading parts

A plugin holding `model.read` can list every part of a model, measure
each one along its own axes, tell identical and mirrored parts apart,
and read its geometry (HEW_API.md §7.4).

**List the parts.** `hew.query.occurrences` returns one row per
placement: every object, group, and instance, with nested components
expanded through each instance that places them. A row's `path` is the
instances above it, so the same definition member appears once per
placement, each with its own `world_pose`. Pass `kinds: ["object",
"instance"]` for the leaves a cut list counts, and leave `include_hidden`
off for what the person sees. A list shows `name ?? definition_name`.

A row's `path` lists instances only, and never the row's own id. A member
of an instance has the path `[...instance.path, instance.id]`. A member of
a group has the group's own `path`, with `parent` naming the group.
`members` returns bare ids, so a member's locator follows that rule. A
door group `grp_d` in the world holding a hinge instance `ins_h`, whose
definition holds `obj_pin`:

```
grp_d    path: []         parent: null
ins_h    path: []         parent: "grp_d"   (a group member: the group's path)
obj_pin  path: ["ins_h"]  parent: null      (an instance member: [...path, instance])
```

`obj_pin`'s locator is `{ path: ["ins_h", "obj_pin"] }`, `[...row.path, row.id]`.

An object row's `world_pose` is its placement's pose (the pose of the
path, with the instance's own pose included), not the object's geometry.
Moving the Object inside its definition leaves `world_pose` as it was,
because the geometry moved, not the placement. To see such an edit, read
`hew.query.measure { path }` and compare its `bbox`.

**From the selection.** `const { ids } = await hew.selection.get();
const nodes = ids.filter((id) => /^(obj|grp|ins)_/.test(id));
const { occurrences } = await hew.query.occurrences({ roots: nodes.length ? nodes : undefined });`
Falls back to the whole model when nothing placeable is selected. A
selection can also hold sketches, guides, or annotations, which `roots`
refuses (`unknown_entity`), hence the filter.

**From the active context.** `const { stack, direct_members } = await
hew.query.context(); const roots = direct_members?.map((m) => m.id);`
`stack` is the editing path a report header records.

**While an editing session is open**, the list is the model as the person
is editing it. Inside a group, the group's members are world rows and
the group itself is a hidden row. Inside a component, its members are
world rows, and the instance the person entered and its siblings are
hidden rows that still list the definition under them, at the pose each
placement would have. `include_hidden: false` is the as-displayed view,
the one a cut list wants.

**Measure a part.** `hew.query.part_frame` with `{ id }` or
`{ path: [...row.path, row.id] }` gives `origin`, `x`, `y`, `z`, and
`extents`. `source` says where the frame came from:

- `definition`: an instance, measured along its definition's own axes,
  scaled by the placement. A mirrored placement keeps a right-handed
  frame (`y` is negated) and reports `mirrored: true`.
- `face`: an object or group, measured along its largest face. `z` is
  that face's outward normal and `x` its longest edge, swapped where
  needed so `extents` read `[length, width, thickness]` (a square part
  keeps its face frame). A board turned at any angle reads its true
  size, and the frame turns with it. A part that is the same after a
  half turn, like a plain box, may come back with an axis reversed after
  it is turned, since nothing in its shape says which way is which.
- `attribute`: an object or group carrying a `hew.part` / `frame`
  attribute, `{ "origin": [x, y, z], "x": [x, y, z], "y": [x, y, z] }`.
  The values are coordinates in the `face` frame `hew.query.part_frame`
  reports for the part without the attribute: `origin` an offset along
  that frame's axes, `x` and `y` directions in it. Echoing that frame
  back (`origin: [0, 0, 0]`, `x: [1, 0, 0]`, `y: [0, 1, 0]`) changes
  nothing. Because the values are relative to the part's own frame, the
  override follows the part through any move or turn. `x` and `y` must
  be unit length and perpendicular within 1e-6, or the attribute is
  ignored. To mark a board's grain running across its width, write
  `x: [0, 1, 0]`, `y: [1, 0, 0]`.

**Read a mesh.** `hew.query.mesh` returns base64 buffers, all
little-endian: f32 positions and normals, u32 indices (counter-clockwise
from outside, mirrored placements included), and a u32 face index per
triangle that matches
`hew.query.topology`'s `faces`. A group or instance concatenates its leaf
objects; `parts` says where each one's indices start. `space: "local"`
reads the part in its own frame (an instance in definition coordinates),
which is what one thumbnail or one 3D preview per definition wants.

**Read topology.** `hew.query.topology` gives one object's vertices,
faces (planes, loops as vertex indices, cylinder surfaces), and edges
(their faces and circle curves). Its indices are valid for the
`generation` it returns only; after any edit, read it again.

### What a row says about a part

Hew does not decide what a part is; a plugin's rule does, from facts each
`hew.query.occurrences` row carries (HEW_API.md §7.4):

- `members`, on every row: `{ objects, groups, instances }`, the node's
  direct members by id, in member order. A group lists its members, an
  instance its definition's, an object three empty lists. Hidden members
  are left out unless `include_hidden`.
- `solid`, on object rows: Model Health's verdict is solid (closed and
  manifold).
- `family` and `family_closed`, on object rows: the seam family the
  object belongs to (an index into `hew.doc.health`'s `families` over the
  whole model, good for the current state only: recompute it from
  `hew.doc.health` after any change, and note that a call with an
  `objects` scope numbers its own families) and whether every shared rim of that family
  can take a cap, so the family can be rejoined with `hew.solid.rejoin`
  (`{family, as: "one_solid"}` answers `{object}`, one undo entry, the
  largest piece's name, tags, and attributes kept; it refuses
  `unknown_family`, `not_cappable`, `rejoin_not_possible`, or a cap or
  union refusal; it takes no generation guard, so run it inside
  `hew.doc.transact` with `expect_generation` when the index was read
  earlier); both `null` for an object in no family.
- `linked`, on instance rows: the definition is a set of linked copies
  rather than a named component.

Group and instance rows carry no `solid` or `family` keys. A typical
rule: a container whose `members` are only objects, every one `solid`,
is one part (a glued-up blank); an object with a `family` whose
`family_closed` is true is a piece of one part split on import; anything
else is read level by level. Hew's own default, in its cut list, stays
"the deepest node whose members are all objects".

### Where a locator's `at` is read

A face or edge locator reads `at` (and `ray`) in the object's own frame,
as `hew.query.faces` and `hew.query.raycast` report them. For an Object
with no placement above it, that is the world frame. For a member reached
through a placement (`{ path: [instance, …, object], at }`) it is the
definition's coordinates, not world coordinates, so the same point is
valid through every placement. When a locator whose path goes through a
placement misses, the `locator_missed` refusal names the frame.

### Reading a container's own Objects

`scope: "own"` on `hew.query.part_frame`, `hew.query.measure`,
`hew.view.snapshot`, and `hew.view.line_drawing` takes a container's own
objects: its direct object members and the objects of its groups, never
the members of a nested instance. A door group holding a panel and a
hinge component measures as the panel alone with `scope: "own"`, and as
panel plus hinge with the default `"all"`. On an object both scopes are
the same; a container with no objects of its own refuses as an empty one
does (`no_part_frame` for `part_frame`). The render commands need a
`selection` for it.

`scope: "own"` includes own Objects that are not closed solids (a stray
face, an imported surface), so a part's frame and extents grow to cover
them. Pass `solids_only: true` on `hew.query.part_frame` or
`hew.query.measure` to leave those out: an Object counts when its row's
`solid` is true. It works with any `scope` and composes with `exclude`.
When it leaves nothing to measure, the answer is the one `exclude` gives
when it leaves nothing (`no_part_frame` for `part_frame`, `-32602` for
`measure`). The default is `false`, which changes no existing answer.

`hew.view.snapshot` with `orient: "part"` and one `selection` entry
renders that part in its own frame: `view: "front"` looks along the
frame's `y`, `top` down its `z`, so every board in a parts list is drawn
the same way however it sits in the model.

### Same part, mirrored part

`hew.query.signature { id | path }` answers `{ shape, mirror, symmetric,
frame: { origin, x, y, z, extents } }` for one object. Two objects with equal `shape` are the same
part in any position; `a.shape == b.mirror` means `b` is `a`'s mirror
image (a left and a right side); `symmetric` means the part is its own
mirror image. The hashes survive a save and reload and any move or turn,
to 1 µm. What a face or edge claims is part of the shape: corners drawn
as a circle, as a regular polygon, or as plain lines are three different
parts, and a part with a cylinder wall, a fillet, a crease or a Smooth
level is not the same part without it. "Link identical copies" compares the
same things, so two parts with equal `shape` can be linked. `frame` is
the part's face frame, `origin` its minimum corner and `extents` its size along the axes; the pose that carries one
matching part onto another is `frame_b ∘ frame_a⁻¹`, and onto its
mirror twin `frame_b ∘ C ∘ R ∘ C⁻¹ ∘ frame_a⁻¹` with `R` a reflection
and `C` the shift to the frame's center, `origin + extents / 2` (a
reflection about `origin` would land the part off by its own size). A
group or instance
refuses `not_an_object`: ask per solid, from the rows' `members`.

### Probing with rays

`hew.query.raycast` answers "what is there along this line" in terms of
parts. A hit gives the occurrence `path`, the `leaf` object, and a `face`
locator that `hew.material.paint`, `hew.solid.push_pull`, and
`hew.query.resolve` take as is (HEW_API.md §7.4).

- **Cavity probing.** From a point inside a cavity, shoot along each axis
  with `all: true` and `max_distance` set to the largest gap that
  matters. The nearest hit in each direction is a face bounding the
  cavity; its `path` says which placed part it belongs to and `normal`
  which way it faces.
- **Contact search.** Shoot from a hardware anchor along the direction
  it attaches, with `exclude` listing the hardware's own placement
  (`[{ path: [...] }]`), so the first hit is the neighbor's face.
- **Occupied-space check.** Shoot with `all: true` along a groove's
  center line. Crossings come in entry and exit pairs per part, so an odd
  count means the line starts inside a part. For volumes, intersect a
  candidate solid with the part using `hew.compute.boolean` with `op:
  "intersect"` (see "Checking before committing"): nothing is created,
  and `measure.volume` is the overlap.

Hidden parts fall through unless `include_hidden: true`.

### Measuring

`hew.query.measure` with `{ id }` or `{ path }` returns a part's `volume`
(m³), `area` (m²), world-axis `bbox`, and `extents`; groups and
instances sum the parts under them. Volume is defined for closed meshes:
an open part adds nothing and is counted in `open_leaves`, and `volume`
is `null` when nothing under the node is closed. Sizes along the part's
own axes come from `hew.query.part_frame`, not from `extents`.

### Thumbnails

A picture of one definition for a parts list or a picker is one
snapshot: `hew.view.snapshot` with `selection: ["cmp_…"]`,
`background: "transparent"`, and `width` and `height` of 128. The
definition renders once at the identity pose however many times it is
placed, framed in a fitted isometric view. Cache the result by the
definition id and the document `generation`; a definition that has not
changed does not need a new picture. The render is synchronous on the
app's single wasm thread, so keep thumbnails small, request them one at
a time, and never request one inside a tool gesture. The picture is the
software rasterizer's shaded look: no textures, edges, or section planes.

### Outlines

A 2D outline of a part in its own frame, for nesting irregular parts on
a sheet, is one call: `hew.compute.outline { id | path, which }`, in the
part frame by default. `which: "largest_face"` gives the loops of the
part's largest face; `which: "projection"` gives its silhouette seen along
the frame's `z`. Both keep arcs and circles seen face-on analytic, so a
hole drilled through the part comes back as one `circle` edge. Outer loops
run counter-clockwise and holes clockwise. `hew.compute.offset` grows or
shrinks such loops for a tool radius or a kerf.

The same outline can also be built from two reads:

- **Any part.** Read the frame with `hew.query.part_frame`, then ask
  `hew.view.line_drawing` for `selection: [the part]`, `format:
  "segments"`, and a parallel camera looking down the frame's `z`:
  `camera: { eye: origin + z * d, target: origin, up: y, projection:
  "parallel", parallel_height: extents[1] }`, with `d` larger than
  `extents[2]`. Segments come back in view-plane meters with `y` up and
  the origin at the camera's target, which is already the part frame's
  `xy`. The outline is the outermost of the `hard` and `silhouette`
  segments; drop the interior edges yourself.
- **Slab parts**, the common case. Read `hew.query.topology` and take
  the face whose `plane.normal` is parallel to the frame's `z` with the
  largest `area`. Its `outer` loop and `holes` are the outline, and its
  edges' `curve` keeps true arcs intact, which is what a polygon library
  wants.

### Setting axes

A plugin holding `model.write` can change how a part is measured
(HEW_API.md §7.4). Each call is one undo step.

- **A component's axes: `hew.component.rebase`.** Give the definition
  (or any instance of it) a new `origin`, `x`, and `y` in its current
  local coordinates; `x` and `y` must be unit length and perpendicular,
  and `z` is `x × y`. The definition's geometry moves into the new
  frame and every placement's pose takes the frame back, so nothing
  moves on screen: every copy stays exactly where it was, and only the
  axes a person sees when they open the component, and the axes
  `part_frame` reports for its instances, turn. Use it to make a board's
  length run along the definition's `x` once, for every copy. The
  result counts the instances it updated.
- **A plain part's axes: `hew.entity.set_frame`.** Objects and groups
  have no axes of their own, so their frame is an override:
  `{ id, origin, x, y }` in the frame `hew.query.part_frame` reports for
  the part without one (the `face` frame, after its length-width swap),
  or `{ id, clear: true }` to go back to it. Echoing that frame (`origin:
  [0, 0, 0]`, `x: [1, 0, 0]`, `y: [0, 1, 0]`) changes nothing; to turn a
  board's grain across its width, write `x: [0, 1, 0]`, `y: [1, 0, 0]`.
  The override follows the part through any move or turn. A component
  instance refuses `not_a_part`; rebase its definition instead.
- **One mirrored copy: `hew.component.flip_instance`.** `{ instance,
  axis }` mirrors one world placement across its definition's local
  `x`, `y`, or `z` plane, leaving the definition and every other copy
  alone, and answers the new pose and `mirrored`.
- **A mirrored part: `hew.entity.flip`.** `{ ids, axis, copy: {} }`
  makes one mirrored copy across the plane normal to `axis` through the
  selection's center (`about: "origin"` or a point moves the plane;
  `plane: { point, normal }` names any plane). The copy is a linked
  placement at a mirrored pose, so a left and a right side share one
  solid; `copy: { linked: false }` bakes independent geometry, and no
  `copy` flips the selection in place.

`hew.entity.move` also copies into a grid in one undo step:
`copy: { grid: [{ count, step }, …] }` with one to three axes, `count`
the number of slots along an axis counting the original, so `[{ count:
2, step: [w, 0, 0] }, { count: 3, step: [0, d, 0] }]` fills the other
five slots of a 2 × 3 field. A grid takes no `translation`; `copy.count`
keeps its own meaning (that many copies at the step and its multiples).

## Linked copies

A copy made over the bus is linked by default, whatever the person's
"Copies are linked" preference says: the object or group copied becomes
the one member of a new definition (it keeps its id, name, tags, and
attributes), a placement takes its spot, and each copy is another
placement. Editing one copy through its definition edits them all.

- **Copy.** `hew.entity.move` and `hew.entity.rotate` take `copy: {
  count?, grid?, linked? }`. The result's `ids` are the new placements
  (`ins_…`) and `linked` lists each wrap, `{ source, instance,
  definition }`, so a plugin holding `source` can switch to `instance`.
  Several boards copied together make one set each; a group makes one
  set. `linked: false` copies independent geometry. The wrap and the
  copies are one undo step.
- **Edit through any copy.** A face or edge locator takes `{ path:
  [...row.path, row.id], at }` in place of `{ object, at }`, `at` in the
  object's own frame as `hew.query.raycast` reports it, so
  `hew.solid.push_pull` and `hew.material.paint` by path change every
  copy. `hew.solid.subtract` with `a: { path }` cuts every copy.
- **Unlink.** `hew.component.make_unique { path, cascade?, deep? }` gives
  the placement at the end of `path` its own definition and answers `{
  component, instance, remap }`, `remap` mapping each copied id to its
  new id. The copy keeps its name and tags and stays a linked set of one.
- **Make component.** `hew.component.promote { component, name }` turns a
  linked set into a named component; a named component refuses
  `not_linked`.
- **Joining.** `hew.solid.union` or `intersect` with a placement operand
  refuses `would_unlink`, since joining splits it from its copies; pass
  `unlink: true` to explode it into plain solids first (the result lists
  `unlinked`).
- **Change sets.** Every `document_changed` and `hew.query.changes_since`
  change set carries `linked` (the wraps) and `copied_from` (`[new,
  source]` pairs); both are empty for an undo.

```js
const r = await hew.entity.move({ ids: [board], translation: [0.5, 0, 0], copy: { count: 3 } });
const set = r.linked[0].definition;       // the shared solid
const { occurrences } = await hew.query.occurrences({ kinds: ["instance"] });
const copies = occurrences.filter((o) => o.definition === set);
console.log(copies.length, copies.every((o) => o.linked)); // 4 true
await hew.component.make_unique({ path: [copies[3].id] });  // one copy goes its own way
```

## Part libraries

A hardware or cabinet-module library is a folder of files the plugin
ships or the user points it at. `hew.component.import_definition
{ bytes_base64, format, name? }` turns one file's bytes (`hew`, `skp`,
`glb`, `gltf`, `stl`, or `dae`) into one component definition with no
placement, and answers `{ definition: "cmp_…", reused, report }`. Place
it as often as needed with `hew.component.place`: a hundred placements
are one definition. The plugin needs only `model.write`; the call
carries the bytes, so no file permission is involved. The plugin supplies
bytes it already holds: a file bundled with it, or bytes it obtained by
whatever means it is permitted. The command also takes a `path` in
place of `bytes_base64`, for `hew-cli` and other unrestricted clients;
a plugin that sets it is refused `path_not_granted`, and the app has no
command that reads a file for a plugin.

The command is model-mutating, so it fits inside `hew.doc.transact`
with the placements, which reach the definition by
`{ "$ref": "<label>#/definition" }`: importing a part and placing it is
then one undo step. Called on its own it answers `{ definition, reused,
report }` directly, as it always has. All the imports of one request
share a 64 MiB limit on their files and images (`import_too_large`).

The definition is keyed by a hash of the format, the units, the bytes,
and any images, so the same file with other units is a different part. Importing
the same file again, in the same session or a later one, returns the same
definition with `reused: true` and changes nothing, so a plugin can call
it every time it needs the part and does not track what it already
brought in. The first import names the definition; to rename it, use
`hew.entity.rename`. A new definition is one undo step; a reuse adds
none. An STL carries no units, so pass `units`; a picture is refused
(`unsupported_for_definition`).

## Checking before committing

Two ways to ask "what would this do?" without changing the document:

- **A dry run** rehearses a whole envelope: `hew.doc.transact` with
  `dry_run: true` runs your commands on a copy and answers exactly what a
  commit would, the same results (the ids a commit would mint included)
  or the same refusal at the same index, with `dry_run: true` beside
  them. Put reads after the edits to read the rehearsed geometry back in
  the same call: a `hew.query.mesh` or `hew.query.measure` on the
  extruded object through `$ref`. Nothing changes: no undo entry, no
  event, no generation move. Use it once, just before you commit, to
  check that the commit will go through and what it will produce;
  `expect_generation` works as it does for a commit.
- **A computation** answers one geometry question: `hew.compute.boolean`,
  `slice`, `shells`, `measure`, `outline`, and `offset` take solids
  (an object by id or path, possibly re-posed, or a prism or box you
  describe inline) and return a volume, a mesh, pieces, or loops. Only the
  operands are copied, so this is the call for a preview on every pointer
  move: "what is left of this board if I cut this groove", "do these two
  parts overlap".

A dry run needs only `model.read`: a command that would need
`model.write` or `attributes.write` counts as a read inside it, because
nothing is committed, so a read-only plugin can check an edit it is not
allowed to make. Your attribute namespace still applies: a rehearsed
write under a namespace you do not own refuses as the commit would.

A dry run cannot rehearse what is not an edit of the model: files, the
library, the screen, the selection, hiding and showing, a Scene's apply,
the windows and the open documents (`hew.doc.save`, `revert`, `new`,
`open`, `close`, `focus`, `hew.meta.documents`), the `hew.plugin.*`
commands, or another plugin's command. Those refuse
`dry_run_host_command`, the ones that only read the app's state (the
document list, the plugin list and activity) included; run them for
real. Undo, `hew.doc.attach` and the other solitary commands are
`-32602` in a dry run, and so is a `dry_run` that is not `true` or
`false`. A dry run copies the whole document, so do not send one per pointer
move.

One computation runs at a time per connection; a second one sent while
the first runs is refused `compute_busy`. Do not queue previews behind
the pointer: when the pointer moves again before an answer arrives, drop
the stale request and send the newest. A computation over more than
2,000,000 triangles is refused `compute_too_large`; compute on one part
at a time.

To cut a part where it sits, in every placement, without creating a
cutter object: `hew.solid.subtract` with `a` as the part's path and `b` a
`{ prism }` or `{ box }` in world coordinates. It is one undo entry, and
undo brings the part back as it was.

## Moving a nested part

A Smart Handle moves, turns, scales, copies, or cuts a part wherever it
is nested, in the same world terms the person drags in, and every copy of
the part follows (HEW_API.md §7, "Transforming a part through a path").

1. **Pick with a path.** `hew.query.raycast` or `hew.query.occurrences`
   gives the part's `path` (the instances above it) and its id. The
   locator is `{ path: [...row.path, row.id] }`.
2. **Move with the same path, by a world delta.**
   `await hew.entity.move({ ids: [{ path: [...row.path, row.id] }], translation: [0.1, 0, 0] })`
   moves the part 100 mm along world +x under that placement. Hew
   applies the move inside the definition, so every other placement of
   it moves too, each through its own pose: a mirrored copy moves the
   mirror image. `rotate` (world `pivot` and `axis`) and `scale` (world
   `anchor`) work the same way. Do not convert to definition space; Hew
   does that.
3. **Copy inside the part's definition** with `copy: { count }` (or a
   grid) on the same call: the copies are new members, so they show in
   every placement. The result's `ids` are the copies.
4. **Cut through a placement.** `hew.solid.subtract({ a: { path: [...row.path, row.id] }, b: cutter })`
   cuts a world cutter body out of the part as it sits in that
   placement; the cutter is consumed, and every placement shows the cut.
   `hew.solid.slice` and `hew.solid.push_pull` take the same path form.

All the parts in one call must be members of one definition reached by
the same path; to move a world part and a nested one together, send two
commands in one `hew.doc.transact`. Each command is one undo entry. While
the person has that definition open for editing, its parts are world
rows, the path form refuses `explode_session_scope`, and the plugin moves
the world rows instead. A copy, a subtract, a boolean between two parts,
or a slice through a path also refuses `explode_session_scope` while the
person has any definition or group open for editing, even an unrelated
one: closing it would gather the new parts into it. Ask the person to
finish editing, then retry.

## Materials

Paint lives in three places, and a face shows the first one it finds:

1. the face's own material (`hew.query.faces` `material`);
2. its object's base material (`material_default` on the object,
   `material` on an object row);
3. for a member of a component, the material of the nearest instance
   above it that has one, walking outward from the member: a nested
   instance's own material wins over its outer instance's.

With none of the three, the face draws in the default gray. This is
SketchUp's rule: painting a component colors only the faces nobody
painted, so a painted face or a painted base keeps its color in every
copy. One definition placed twice can show two colors, one per
placement.

**Writing.** `hew.material.paint` sets each kind (one undo step each):
`{ face }` paints one face; `{ id: "obj_…" }` sets an object's base;
`{ id: "ins_…" }` sets that placement's own material, nested placements
included; `{ id: "cmp_…" }`, or `{ id: "ins_…", scope: "definition" }`,
sets the base of every object the definition owns (its members and the
objects in its member groups, not the geometry of components nested in
it). `material: null` clears. A definition id takes only `scope:
"definition"`, an object id no scope; anything else is `-32602`.
`hew.material.replace` without `object` also switches every instance
whose own material is `from`.

**Reading.** `material_effective` is what a node's unpainted faces show,
before any face's own paint:

- on an `hew.query.occurrences` row: for an object, its base, else the
  nearest painted instance on the row's `path`; for an instance, its
  own material, else the nearest painted instance above it; `null` for
  a group. `material` on the row is an object's base or an instance's
  own.
- on `hew.query.entity` for an instance: its own material. An id names
  no path, so a nested placement's inherited material comes from its
  occurrence rows.
- per face from `hew.query.faces` called with `path` (an occurrence
  path ending at the object): the face's own, else the base, else the
  inherited material. Called with `object`, faces report only their own
  `material`.

A cut list grouping parts by material reads `material_effective` from
the occurrence rows and lets a face's own paint (edge banding, veneer)
override it per face.

**In the app.** At the top of the editing context, the Paint tool
paints the placement a click lands on, and outlines it while the
pointer is over it; inside that component's editing context, a click
paints the face, which changes it in every copy. Alt-click samples the
material the clicked face inherits, the nearest painted placement on
its path. Exploding a painted placement gives every object without a
base, and every nested placement without a material of its own, the
placement's material, so nothing changes color.

## Attributes

A plugin keeps its own data on the model in attribute dictionaries
(HEW_API.md §8): namespace → key → value, written under the plugin's id
or a namespace its grant names. Every entity and the document carry
them, and so do a solid's faces and edges, which have no ids: address
one by locator, `{ "face": { object, at } }` or `{ "edge": { object, at
} }`, as the target of `hew.attr.set`, `hew.attr.get`, and
`hew.attr.delete`. `hew.query.faces` and `hew.query.topology` report
each face's and edge's dictionary as `attrs` (`{}` for none), and a
change set names a write under the object with `scope: "face"` or
`"edge"`. A sketch edge has no edge dictionary (`not_a_solid_edge`);
keep sketch data on the sketch.

**How a face or edge dictionary travels.** It moves with its element
through every edit, by one rule per kind of change:

- **Kept.** An element that keeps its identity keeps its dictionary: a
  face push/pull moves, an edge an operation reuses, and everything a
  transform, copy, explode, make unique, or library insert carries.
- **Inherited.** A face built from another one takes that one's
  dictionary: both halves of a split, the new face of an imprinted shape,
  every piece of a re-trace, each face of a boolean or slice result (from
  the operand face it came from; where both operands contribute the same
  patch, the first operand's), both faces of a thickened sheet, and each
  face of a solid split into pieces. Both pieces of a split edge take its
  dictionary.
- **New.** An element built from nothing has none: push/pull and boss
  walls, extrusion and Follow Me faces, capping faces, and the edges of a
  cut or an imprinted loop.
- **Merged.** When two faces or two edges become one, the survivor keeps
  its own dictionary and the other one's is dropped; there is no size
  comparison. Undo brings it back. A seam between faces whose
  dictionaries differ is part of the solid, as a seam between differently
  painted faces is: cleaning up seams after a boolean leaves it, and the
  drawing tools treat it as the solid's own edge, not as a line that can
  be erased.
- **Rebuilt edges.** Booleans, slices, thickening a sheet, and splitting
  a solid into pieces rebuild every edge from positions, so edge
  dictionaries do not survive them. Face dictionaries do. A plugin that needs an edge marked across a
  boolean marks it again afterwards (or keeps the mark on the faces).

A cut list marking edge banding therefore keeps the band on the edge
through push/pull, copies, and cuts across a face; after a boolean, a
slice, or any other edit that rebuilds edges, the band is gone and the
plugin marks the edge again.

### The document id

A saved document carries a persistent id, `document_id`: a UUID in
lowercase hyphenated text (HEW_FILE_FORMAT.md §2). It exists so state a
plugin keeps per model but not in the model, such as per-document
storage and provenance, can key on the document across sessions. Hew
mints it the first time the document is saved, Save As to a new name
and copies of the file keep it, and it never changes after. A document
that has never been saved has none: `hew.meta.documents` and the
`document_opened` and `document_saved` events report `null` for it, so
anything a plugin keeps for an unsaved document lasts only for the
session, until a save gives the document its id. A library item made
from a whole document does not carry the source's id; a document opened
from it gets its own on its first save.

## Actions and menus

An action puts one of a plugin's commands, or one of its windows, into
Hew's own interface. It is declared in `contributes.actions` and placed by
`contributes.toolbars` and `contributes.menus` ("Manifest" above). A plugin
writes no interface code for any of it.

| Where | What shows |
|---|---|
| Command palette | every action, in a Plugins group, with the plugin's name beside it |
| Menu bar | items listed under a root (`file`, `edit`, `object`, `view`, `draw`, `tools`, `camera`, `window`, `help`) come after Hew's own items in that menu, with the plugin's name in the dim slot a shortcut uses |
| The plugin's own menu | the `plugin` root is a menu named after the plugin, between Tools and Window |
| Tool rail | each toolbar is a group of buttons after Hew's own groups. View ▸ Toolbars lists the toolbars of enabled plugins and remembers which are hidden |
| Contextual dock | the `dock` and `context` roots both add verbs to the dock that follows the selection |
| Shop Mode | the `shop.document` and `shop.settings` roots add rows to those two menus |

Items are ordered by plugin id, then by their order in the manifest. On the
macOS desktop the menu bar is the native one: an item reads
`Label (Plugin name)`, shows no icon, and the menu holds the items of the
focused document window. Windows and Linux desktops use Hew's own menu bar.

A toolbar button with no usable icon shows a generic one, with its label as
the tooltip. An item or button written `tool:<tool id>`, and an action whose
command is `tool.activate:` or `tool.toggle:`, is shown disabled with the
note "Available with plugin tools": plugin tools do not exist yet, and the
tool id is checked for form only.

**`when`.** An action's `when` clause says when the action applies. It is
checked against the window's state every time that state changes:

| Name | Type | Value |
|---|---|---|
| `selection.count` | number | how many entries `hew.selection.get` would answer |
| `selection.kind` | string | `object`, `group`, `instance`, `sketch`, `mixed` or `none` |
| `selection.kinds` | set | the kinds present, guides and annotations included; only on the right of `in` |
| `context.depth` | number | open edit sessions plus in-context entries; 0 at the top level |
| `context.kind` | string | `root` at depth 0, else the kind of the innermost entry |
| `tool.active` | string | the active tool's name, as `tool_changed` reports it |
| `document.saved` | boolean | the document has no unsaved changes |
| `platform` | string | `desktop`, `web` or `shop` |

The operators are `==`, `!=`, `&&`, `||`, `!`, parentheses and `in`, as in
`selection.count == 1 && selection.kind in ['object', 'group']`. There is no
`<` or `>`. Types are checked when the manifest is read: a number compared
with a string refuses the manifest (`when_invalid`). A bare name is true
when it is a non-zero number, a non-empty string, or `true`. `!` applies to
the whole comparison after it. The full grammar and every case both parsers
are held to are in `crates/plugin-manifest/tests/golden/when-cases.json`.

`when` sees what the bus sees. A selection of lines being drawn, which
`hew.selection.get` does not report, counts for nothing: count 0, kind
`none`. Guides and annotations count toward `selection.count`, give kind
`none` by themselves and `mixed` beside a node. Shop Mode has no selection,
so there the count is always 0 and `document.saved` is always true; gate a
Shop item on `platform`, not on the selection.

**What an item looks like in each state.**

| State | Menu item, toolbar button, dock verb | Palette entry |
|---|---|---|
| `when` is false | shown disabled | hidden |
| The plugin crashed or is blocked | shown disabled, with a tooltip naming the state | hidden |
| The plugin is idle and unloaded | enabled; running it starts the plugin | shown |
| The plugin is turned off or uninstalled | absent | absent |

A click on an action that is already running is ignored, and so is a click
on an item whose `when` turned false after the menu opened. A click while
another plugin command holds the document is dropped without a message, as
Hew's own menu items are.

**Running an action.** Hew calls the action's command with its `args` as
params, on a connection of Hew's own. The handler's context has
`origin: 'user'`, which no other caller can produce. An edit the handler
makes is the plugin's: the Changes panel shows the plugin's name on the
entry (its id once it is no longer installed). Undo shows the command's
`label`. A command that declares none takes the label of the first
transaction its handler commits that records a change and has one, as
`hew.commit(fn, { label })` gives; Hew cleans that text and caps its
length. Failing both, Undo shows the command's name, so give every command
that edits a `label` or a labeled commit. An action whose command is
`ui.open:<window id>` opens that window with `args` as its params.

The click is also a user activation for the plugin ("Activation" under
"Windows" below), and the command it starts counts as activated for as long
as it runs.

**Shop Mode.** Shop shows `shop.*` items only, and hides an action that
opens a window or whose command is declared `mutating`: Shop cannot change
the model, and a plugin has no windows there. Toolbars and dock verbs do not
appear in Shop. A command declared `read_only` that writes anyway is refused
on the plugin's own grant, and a handler that does not catch that fails its
command.

Plugin actions have no keyboard shortcuts.

## Windows

A plugin window is a floating window inside Hew that shows a page from the
plugin's package. It is declared in `contributes.windows` and needs no
permission; the consent sheet says "Shows its own windows and panels" for a
manifest that declares one. Shop Mode has no plugin windows: every window
command there answers `not_available_in_shop`.

**Where plugin windows are on.**

| Where Hew runs | Plugin windows |
|---|---|
| The web app, in any browser on any system | on |
| Linux desktop | on |
| macOS desktop | on |
| Windows desktop | on, not yet checked on a real PC |

Plugin windows are on everywhere but Shop Mode. They are on where their
tests passed and also where a test has not been run: an unrun test is
recorded under "Untested" in the engine record and turns nothing off
(`app/src/plugins/windowsGate.ts`). On Windows the runs were made in a
virtual machine, where a gray rectangle covered part of the model while
a window was open; a real Windows PC has not been tried. Where a
window's page may be able to reach the network, the person is warned
before the plugin is installed or turned on ("What the consent sheet
shows").

On a Linux desktop whose WebKitGTK is older than 2.42 windows open too, but
that version cannot turn off link preconnect, which a page could use to reach
the network. Hew says so before the plugin is turned on: the consent sheets,
the plugin's cards and page, and the shell's own confirmations carry the
warning that its window may be able to send what the plugin reads to the
internet. The same warning shows until the shell has answered that link
preconnect is off.

Opening a window starts the plugin if it is enabled and not running. There
is one instance of each window id. Nothing is reopened when Hew starts.

| Command | Params | What it does |
|---|---|---|
| `hew.ui.open` | `{window, params?}` | opens the window; if it is open, brings it to the front and replaces its params. `params` is any JSON value, at most 65,536 characters as text |
| `hew.ui.close` | `{window}` | closes it |
| `hew.ui.window.set` | `{window, size?, position?, title?}` | `size` is `[width, height]` or `"default"` (the manifest's `default`); `position` is `[x, y]` from the viewport's corner or `"center"`. Hew keeps the window inside its own and no smaller than its `min` |
| `hew.ui.window.focus` | `{window}` | brings an open window to the front. It does not take keyboard focus |
| `hew.ui.toast` | `{text, kind?}` | a short message under the plugin's name; `kind` is `info`, `warning` or `error`. At most 5 in 10 seconds, repeats combined |
| `hew.ui.ask` | `{title, fields, buttons?}` | a form Hew shows; see "Asking the person" |
| `hew.ui.open_url` | `{url}` | asks the person to open a web page; see "Opening a link" |

Only the running plugin's own connection is answered. A socket client, the
CLI or an agent gets `host_capability_missing`, and so does any of these
wrapped in `hew.doc.transact`. An unknown window id is `unknown_window`; a
command that needs the window open is `window_not_open`.

### What Hew draws

Hew draws the title bar: the plugin's icon and name, the window's title and
a close button. The plugin cannot remove it or draw over it, and the window
has an accent border, so a plugin's window is never mistaken for Hew's. The
close button always works. A window is at least 48 by 48 pixels and its
title bar goes compact under 160 pixels wide. Hew remembers each window's
place and size per plugin and window id, for every document window, until
the plugin is uninstalled.

### The page

The page runs in a sandboxed frame that may run scripts and nothing else. It
has no access to Hew's page and no connection to the bus: it reaches
`hew.*` commands through the plugin's background. Its `console` goes to the
browser's developer tools only.

A page is cut off from storage and, except as "What a window can still
reach" says, from the network:

- `fetch`, `XMLHttpRequest`, `sendBeacon`, WebSockets and every other
  request are refused by the frame's policy.
- WebRTC is refused. The policy blocks it where the engine honors that, and
  Hew's boot script makes `RTCPeerConnection` and its companions unusable
  before any page script runs. In Chromium, which ignores the policy's
  WebRTC rule, the boot script is the only barrier.
- `localStorage`, IndexedDB, the Cache API and cookies are refused.
- A page cannot start a Worker: `new Worker`, a module Worker and
  `SharedWorker` all fail. Heavy work belongs in the background, which can
  start Workers and passes results to the page.
- A page has no frames, no `<link>` but a stylesheet and no
  `<meta http-equiv>`: see "What a page's document may not hold".

What a page should keep it asks its background to keep, with `hew.storage`.

Hew builds the page from the window's `html` file:

- Scripts run in document order, each after the one before it has loaded.
  Inline scripts and `<script src>` both work. A `type="module"` script
  runs, but its own `import`s are not resolved, so ship one bundle.
- Stylesheets linked from the package become `<style>` text. Images and
  fonts referenced from the HTML or the CSS (`png jpg jpeg gif webp svg
  woff woff2 ttf otf`) are inlined. A URL inside a stylesheet is relative
  to that stylesheet.
- `<meta>`, `<base>`, `<iframe>`, `<object>`, `<embed>`, `<frame>` and
  every `<link>` that is not a stylesheet are removed, from the content of
  a `<template>` too. Inline `on...=` attributes do not run; use
  `addEventListener`.
- `document.readyState` is already `complete` when the first script runs,
  and no `DOMContentLoaded` or `load` is fired for it.
- `hew`, the theme tokens and the UI kit exist before the first script.

Limits: the HTML file at most 4 MiB; at most 256 referenced files and
64 MiB in all. A missing script or stylesheet, HTML that is not UTF-8, or a
page that does not finish starting in 10 seconds closes the window and
writes one line to the plugin's log. A missing image is dropped.

`alert`, `confirm`, `print`, downloads, pop-ups, form submission and the
context menu do nothing. A click on a link never navigates the page: a
`#fragment` link scrolls to its target, an `http` or `https` link asks the
person through "Opening a link", and any other link does nothing. A page
that navigates itself from script does not get the document it asked for.
Where the engine shows an error page for the refused load (Chromium), Hew
closes the window (`window_closed`, reason `host`); where the engine leaves
the page as it was (Firefox), the window stays. A file dropped on a plugin
window is handled by Hew, as a drop anywhere else is.

In developer mode Library > Plugins checks each window's page and lists
references that point outside the package.

### What a page's document may not hold

Three things reach the network, or a document without Hew's boot script,
without asking the frame's policy first: a `<link>` that is not a stylesheet
(`preconnect`, `dns-prefetch`, `modulepreload` and the like), a frame
(`iframe`, `frame`, `frameset`, `object`, `embed`), and a
`<meta http-equiv>`. A page can put none of them in its document from script
either. Each thing Hew removes or refuses writes one line to the page's
console, and the script goes on:

- `document.createElement('iframe')` and the other frame names give an inert
  `<hew-removed>` element. `customElements.define` with `extends` a frame
  element throws.
- A `<link>` takes no `rel` but exactly `stylesheet`, by any call, and a
  `<meta>` takes no `http-equiv`. The call does nothing, and an element
  already in the document leaves it.
- `innerHTML`, `outerHTML`, `insertAdjacentHTML`, `setHTMLUnsafe`,
  `createContextualFragment` and `DOMParser` work, without those elements in
  the result. `shadowrootmode` is taken off a `<template>`, so markup makes no
  shadow root: call `attachShadow`. A root made there is never `clonable`.
- A call that inserts a node (`appendChild`, `append`, `replaceWith`,
  `Range.insertNode`, `table.caption = ...` and so on) does nothing at all
  when what it is given holds one of them, or a `<link>` with no `rel` yet.
  Set `rel` before you insert a stylesheet link.
- `document.write`, `writeln` and `open` do nothing. Once a page has loaded
  they would replace the document; build the page with the DOM instead.
- Pasted markup that holds one of them comes in as plain text. A `<meta
  charset>` or `<meta http-equiv="content-type">`, which many programs put on
  the clipboard, does not count: that paste keeps its formatting.

These are absent, so calling one throws a `TypeError`: `setHTML`,
`Document.parseHTML`, `Document.parseHTMLUnsafe`, `XSLTProcessor`, and
wherever the engine has them `appendHTML`, `prependHTML`, `beforeHTML`,
`afterHTML`, `replaceWithHTML` and every `stream...HTML` form. The
`...HTMLUnsafe` calls that stay take no options.

Where the engine has Trusted Types the frame requires them, and Hew's boot
script owns the one `default` policy: a page passes plain strings as usual,
and `trustedTypes.createPolicy` throws. A library that makes a policy of its
own must do without one when that fails.

The known limits:

- The guard runs in the same page as the plugin's code. It is written to
  leave no way around it, but it is not a barrier the engine keeps. On the
  Linux desktop the shell also turns link preconnect off, which is one.
- `select[i] = option` and `select.options[i] = option` are handled by the
  engine with no call Hew could stand in front of. An `<option>` that held a
  forbidden element would go in that way. No call makes such an option.
- Behind all of it Hew watches the document and every shadow root. If a
  forbidden element is found there it is removed and the window is closed
  (`window_closed`, reason `host`), with a line in the plugin's log: "the
  window main closed: its page held a <link> that a plugin window may not
  have". By then a link hint may already have connected.
- Name lookups have not been observed on any engine in a run whose
  control proved a lookup would have been seen. In one Chromium run with the
  machine's resolver replaced, a script-made preconnect, `dns-prefetch`,
  `prerender`, a frame and a remote self-navigation each caused a
  lookup, before the guard existed. It has not been repeated with the
  guard.
- macOS app and Safari: with the route check plugin
  (`plugins/examples/route-check`) a listener heard its control and no
  connection from a window, by any route the plugin tries. Name lookups
  were not checked.
- Windows app: with the route check plugin, in a virtual machine, a
  listener heard a connection from a window that navigated itself to a
  remote address, and nothing by any other route the plugin tries
  ("What a window can still reach"). Name lookups were not observed.
- Neither WKWebView nor WebView2 documents a switch for link hints.

### What a window can still reach

**On the web app in Chromium, and in the Windows app, a window's script can
still open connections to a host of its choosing.** `location.href = 'https://<any name>/'`, `assign`
and `replace` are refused by the policy of Hew's own page, but Chromium
connects to the host before it refuses. No request is sent: no path, query or
body leaves. What does leave is the host name, in the name lookup and, for an
`https` address, in the TLS hello, and the port. A script can put data of its
own, the model included, into that name.

It is not small. A name holds up to 253 characters, and in the measured run
one window connected to 500 addresses from a single loop before Hew closed
it. `hew.ui.open` needs no click, so the background can open the window
again; 40 openings in 20 seconds all connected. The person sees the window
close (or flash) and a line in the plugin's log, "the window main closed: it
left its page". Hew does not stop the plugin.

Nothing in the page can prevent it: `location` cannot be replaced, the
`navigation` object's `navigate` event does not fire in a window, and
tightening the host page's `frame-src` (measured with `'none'` and `'self'`)
does not stop the connection. Firefox, measured in the web app, and WebKit and
the Linux desktop, measured in the probe with a single navigation, connect to
nothing. In the macOS app and in Safari a listener heard no connection from
the same navigation, and name lookups were not checked.

The Windows app allows what Chromium allows. In a virtual machine, a window
that navigated itself to an address given by IP reached the listener: a TLS
hello for `https`, a TCP connection for `http`. An address given by host name
was tried once, and without a packet capture that attempt cannot be judged.
Name lookups were not observed for the same reason. The counts above (500
addresses, 40 openings) were measured on Chromium in the web app and were
not repeated on Windows.

**On a Linux desktop with a WebKitGTK older than 2.42, a window's page can
open a connection with link preconnect.** A `<link rel="preconnect">` that
gets past the window's guard connects to a host and port of the page's
choosing, sending nothing else, and Hew cannot turn the feature off there.
The window still opens, with the warning described above.

What the host page's policy does stop is every such document and request: it
allows no frame but Hew's own origin, so a window cannot turn into a `data:`,
`blob:` or remote document, which would run with no guard. No Hew page policy
may admit a frame from anywhere else. On the web build a window can also send
one request to Hew's own origin, with a query it chose.

### Talking to the background

In the page:

```js
const rows = await hew.background.call('parts', { scope: 'selection' })
const stop = hew.background.on('changed', (data) => render(data))
hew.window.id                 // the window's id
hew.window.params             // what it was opened with
hew.window.onParams((p) => {}) // opened again while open
```

In the background:

```js
hew.surfaces.handle('parts', async (params, ctx) => {
  // ctx.window, ctx.surface, ctx.signal
  return listParts(params.scope)
})
hew.surfaces.post('main', 'changed', { count: 3 })  // false if not open
hew.surfaces.list()                                 // [{ window, surface }]
```

Values are structured-cloned, so an `ArrayBuffer` travels without a copy:
pass `{ transfer: [buffer] }` to `call`, a transfer list to `post`, or wrap
a handler's return value in `hew.surfaces.transfer(value, [buffer])`.

`call` rejects with a `HewRefusal` whose `name` is the handler's own refusal
name, or one of:

| Name | When |
|---|---|
| `no_handler` | the background registered no handler of that name |
| `handler_failed` | the handler threw, or returned something that cannot be cloned |
| `invalid_call` | the params cannot be cloned, or `timeout_ms` is out of range |
| `too_many_calls` | more than 64 calls from this window are in flight |
| `timeout` | no answer within `timeout_ms` (default 30 seconds, at most 10 minutes); the handler's `ctx.signal` aborts |
| `background_stopped` | the plugin stopped, or the window closed |

A call that opens a file dialog should pass a longer `timeout_ms`, or ask
for the target in a short call of its own.

**A window handler's bus calls belong to whatever command is running.** The
SDK cannot tell which code made a bus call. While exactly one of the
plugin's commands is running, a call made by a `hew.surfaces.handle`
handler is treated as part of that command:

- an edit joins that command's undo entry, and is rolled back if the
  command is aborted;
- a write is refused `read_only_forward` while only read-only commands are
  running ("Commands" above);
- a file dialog pauses that command's clock;
- a call still in flight when the command ends is refused `forward_ended`.

A window handler that edits the model should do it by running one of the
plugin's own mutating commands, and should try again after
`forward_ended` or `read_only_forward`.

### Activation

Some commands work only right after the person acted on the plugin:
`hew.files.save_target`, `hew.files.open`, `hew.clipboard.read_text`,
`hew.ui.open_url` and `hew.permissions.request`. Otherwise they answer
`no_user_activation`. Two things count:

- A real pointer press or key press inside one of the plugin's windows. It
  counts for 5 seconds and for one such command.
- A click on one of the plugin's actions. The command it starts may use
  these commands for as long as it runs, except that it gets one clipboard
  read ("Clipboard" below), and, in a browser with no save dialog, one save
  target ("Files" below).

A click in the page reaches the background through `hew.background.call`,
which Hew does not see, so there the 5 seconds are all there is. Ask for the
file target or the permission first, then do the slow work. Events a page
makes itself (`dispatchEvent`, `element.click()`) count for nothing.

### Focus

A plugin window gets the keyboard when the person clicks in it or tabs
into it, and not otherwise. Opening a window, `hew.ui.window.focus` and
`hew.ui.open` on an open window raise it without taking the keyboard.

A window is in use while the pointer is over it, or while it holds the
keyboard from such a click or Tab. For a page, that means:

- **While the window is not in use, focus calls do nothing.** `focus()` on
  an element or on `window`, `select()`, `setSelectionRange()` and a
  `<dialog>`'s `show()` and `showModal()` return without effect. They work
  again the moment the window is in use, so a page that focuses its search
  field when the person clicks in it needs no change. A page that wants a
  field focused when its window opens should do it on the person's first
  press, not on load.
- **While the person is typing in Hew, the window waits.** With the
  keyboard in one of Hew's own text fields or dialogs, a plugin window
  takes no input at all. The person's next press on the window gives it the
  keyboard, and that one press does not reach the page: no `mousedown`, no
  `click`. The press after it does.
- **That press still puts the keyboard in a text field under it.** Hew
  focuses the field and the page gets the `focus` event and nothing else,
  so one click and then typing works. A text field here is a `textarea`,
  an editable region (the whole region is focused, not the element inside
  it), or an `input` that takes text. A press on the text of a field's
  `label` counts as a press on the field, unless it lands on a button, a
  link or another control inside the label. Checkboxes, radio buttons,
  sliders, color and file inputs, buttons and `select` are not focused:
  they act on the press after. So does a custom widget that focuses a
  field from its own handler, since no handler runs. An `input` or
  `textarea` gets its caret back where it was (measured on Chromium and
  WebKitGTK); for an editable region nothing is promised. A click places
  the caret as usual once the window has the keyboard.
- **When Hew takes the keyboard, the caret leaves the window.** A caret
  left in a field would take the next key as well as Hew, which WebKit
  does. So when a window stops being in use, Hew removes the caret and
  any selection in an `input` or `textarea` that is not focused; those
  fields keep their own copy. A range selected in an editable region is
  kept, because nothing could restore it. A range selected over ordinary
  text is never touched. After the person comes back with a press that
  focuses no field, keys go to Hew and edit nothing in the window until
  they click in a field. While a kept range waits like that, Tab still
  moves through the window's controls and a focused control gets its own
  keys; only keys that would write or delete are held off the range. On
  macOS that includes the Ctrl keys, which edit text there (Ctrl+D, Ctrl+H,
  Ctrl+K); they still reach Hew.
- **A page that takes the keyboard anyway is stopped.** If a page gets the
  focus by some other route while the person is typing in Hew, Hew puts the
  focus back at once and writes a line to the plugin's log. The third time
  in one run, the plugin is stopped, its windows show "It took the keyboard
  while you were typing.", and the page is removed until the person presses
  Reload.

With the keyboard in the viewport and not in a text field, a page that
gets the focus by another route without the person's click has it put back
within about 150 ms, with the same log line.

**A key Hew takes writes nothing in the page.** With no text field of the
window focused, a single character that Hew takes as its own reaches the
page as `keydown` with `defaultPrevented` already true, and no `keypress`
or `beforeinput` follows. The modifier does not matter: Shift and Alt
characters are covered, and on macOS so are the Ctrl keys, which are text
bindings there. Command chords were already prevented outside the macOS
app, where the native menu has them. Space is prevented only when a
selection sits in a field that is not focused, so it still scrolls a page.
Enter, Tab, the arrows and the digits stay the page's and are not
prevented.

Backspace, Delete and Cut are decided later, so that a page can keep
them (see "Keyboard"). With nothing focused they reach the page's
handlers with `defaultPrevented` false. Hew takes the key only if no
handler prevented or stopped it, and then prevents its default itself;
either way the key edits nothing in the page. The exception is a range
kept in an editable region: until the person clicks in the page, these
keys arrive already prevented like the others, and a page keeps one by
calling `preventDefault()` on it again.

For authors: listen for `keydown`, not `keypress`. Do not skip a key
because `defaultPrevented` is set if the window has its own use for it.
Handle Delete on the document, not only on a focused row or button, and
call `preventDefault()` when the page acts on it: on macOS a click does
not focus a button or a checkbox, so there the key arrives with nothing
focused and Hew takes it unless the page says otherwise.

Measured, and the limits that remain:

- From the press to the field having the keyboard took 2 to 11 ms
  (median 3) over 30 presses on the Linux desktop, and 7 to 48 ms
  (median 12) in a run on a busier machine. A key pressed in that same
  instant goes to Hew. macOS, Windows and the browsers are not measured.
- A closed shadow root is not entered. In WebKit, a selected range (not
  a caret) in an `input` or `textarea` inside one can still take the
  first key after Hew hands the keyboard back, if the page keeps that
  key; so can a Space typed with a caret in an editable region inside
  one. An engine without `Selection.getComposedRanges` has the first
  limit for open roots too.
- In WebKit, with a button focused and a caret still in an editable
  region, a digit or an arrow edits or moves in that region. The engine
  does that in any page, and Hew leaves it alone.
- While a range is kept in an editable region, a page that keeps
  Backspace, Delete or Cut by returning `false` from `window.onkeydown`
  is not heard; it must call `preventDefault()`.
- If the person has rebound Delete or Cut to another key, Hew takes that
  key without waiting for the page's handlers. A focused control still
  keeps it.

When a sheet Hew showed for the window closes, the focus goes back into
the window it came from.

Hew finds the focused field inside shadow roots, closed ones included,
only when the root was made with `attachShadow`, which is the only way to
make one in a plugin window (see "What a page's document may not hold").

A press that arrives with no pointer position before it, which only a test
driver makes, lands on Hew's shield and opens the window; the next press
reaches the page. A text field under that press gets the keyboard, as above. A window that opens, moves, resizes or comes to the front
under a pointer that is resting is hovered without a move, so the first press
on it reaches the page.

**The first touch is a known limit for 1.6.0.** On a touchscreen, the first
tap into a plugin window that is not in use gives the page `mousedown`,
`mouseup` and `click`, and no pointer or touch events. The tap opens the
window, and the second tap is a whole press, with `pointerdown` as well. A
touch is hit-tested once, at `touchstart`, and nothing under a resting finger
opens the window first, so the shield takes it. The limit comes back each
time the person returns to the window from the model. Plugin windows do not
open in Shop Mode. Measured on Chromium only.

For authors: act on `click`. A control that acts on `pointerdown` or
`touchstart` alone does nothing on that first tap. The UI kit's
`<hew-button>` and the example windows act on `click`.

### Asking the person

`hew.ui.ask {title, fields, buttons?}` shows a form under the plugin's name
and answers `{values}`, one per field id, or `{cancelled: true}`. It needs
no open window and no activation. A field is `{id, kind, label, default?,
placeholder?, min?, max?, step?, options?}`; `kind` is `check`, `text`,
`number`, `length` or `select`. A `length` is entered in the person's units
and returned in meters. At most 16 fields. `buttons` is the pair of labels
`[accept, cancel]`; Cancel is the default button.

One form per plugin at a time: a second call while one is open is refused
`request_pending`. The form closes, answering cancelled, when the plugin
stops.

### Opening a link

`hew.ui.open_url {url}`, or a click on an `http`/`https` link in a page,
shows a sheet with the host on its own line and the whole address under it,
and opens the page in the person's browser only if they confirm; the
answer is `{opened}`. It is asked every time, which is why no permission
is needed. Refused, in this
order: an address that does not parse, has a scheme other than `http` or
`https`, holds a user name or password, or holds whitespace or control
characters (`url_scheme_refused`); one over 2,048 characters
(`url_too_long`); no activation (`no_user_activation`); a sheet already open
for the plugin (`request_pending`). An internationalized host is shown in
its `xn--` form. What opens is the parsed address, not the text as given.

### How long a dialog may hold a command

A form, a link sheet, a file dialog or a permission request stops the clock
of the command it was opened from, so the person is not timed out while
reading. One command gets 5 minutes of that in total, across all its
dialogs. When they are used up the command's own timeout runs again,
dialog open or not, and a dialog still open then is closed as cancelled.
While a mutating command waits on a dialog it holds the document; the
person can cancel it from the busy notice at any time.

### When things change under a window

| What happens | The window |
|---|---|
| The document is closed, replaced or reverted | stays open. The page's node ids are stale: the background hears `document_opened` or `document_closed` and must tell the page to drop them |
| The plugin crashes or is stopped | shows a "Stopped" overlay with a Reload button. The page under it takes no input, and pending `hew.background.call`s reject `background_stopped`. A plugin stopped for taking the keyboard has its page removed as well |
| The plugin is blocked | shows the overlay with the reason and no Reload |
| The plugin reloads (Reload, a permission taken back, a changed folder in developer mode) | is rebuilt with the params it last had, once the background is ready |
| The plugin is turned off or uninstalled | closes |
| An update removes the window from the manifest | closes |

A plugin with an open window, or a dialog waiting, is not unloaded for
being idle. Each document window runs its own copy of a plugin, so a crash,
a Reload and an idle unload are per window.

The background learns of a close from the `window_closed` event, params
`{window, reason}` with `reason` one of `user` (the close button), `plugin`
(`hew.ui.close`) or `host` (the page navigated, failed to start, or an
update removed the window). `surface_closed {window}` comes first when the
page navigated. Only the plugin that owns the window receives these, and
only while it is running: nothing is sent when it is turned off, uninstalled
or has crashed. `hew.surfaces.post` to a closed window returns `false`.

### Limits

A page may send Hew at most 200 messages and 1 MiB of text a second through
its own channel (key presses, file requests, error reports); past that the
plugin is stopped. Traffic between a page and its own background is not
metered. A page that spins without yielding freezes Hew's window, because a
frame shares its thread and a page cannot start a Worker: keep heavy work
in the background, or in a Worker the background starts.

## Keyboard

Keys typed in a plugin window still drive Hew, within what the plugin may
do.

| Key | With focus in a plugin window, outside a text field |
|---|---|
| Tool keys and navigation: the standard views, View Home, Zoom Extents, orbit | reach Hew |
| Undo, Redo, next and previous Scene | reach Hew only when the plugin holds `model.write` |
| Delete, Backspace, Cut | reach Hew when nothing in the window has the focus and the page does not handle the key; no permission is needed |
| Save, New, Open, Close, Print, Export, show or hide axes, fly mode | never reach Hew |
| Escape | returns keyboard focus to the viewport |
| Enter, Tab, arrows, digits | stay in the page |
| Page Up, Page Down, Home, End on a slider, a radio button or a `<select>` | stay in the page |
| Space on a button, a link, a `<summary>`, a checkbox, a radio button or another `input` that is not a text field | stays in the page |
| A letter or other single character on a `<select>` | stays in the page, where it picks an option |

Delete, Backspace and Cut act on the model's selection after the person
clicks an empty part of a window, because that is what they are looking
at. With one of the page's controls focused they stay in the page, and
Hew does not act. A control here is a `button`, a link, a `summary`, a
`select`, an `input` that is not a text field, a `hew-button`, an
element with a widget `role` (`button`, `link`, `checkbox`, `radio`,
`switch`, `slider`, `spinbutton`, `combobox`, `listbox`, `option`,
`menu`, `menubar`, a `menuitem` role, `tab`, `tablist`, `tree`,
`treeitem`, `grid`, `gridcell`, `row`), or an element with a `tabindex`
of 0 or more. A panel that takes the focus through `tabindex="-1"` is
not a control, so a click on it does not hold the keys back. A page that
handles one of these keys itself, anywhere in its document, keeps it by
calling `preventDefault()` or `stopPropagation()` on the `keydown`: Hew
decides after the page's handlers have run. Text selected in the window
does not change this: Copy takes that text, and Delete and Cut never
edit a region that is not focused.

A command is classed by what it does, not by its key, so a key the person
rebound follows the same table. Digits stay in the page because a digit
that reached Hew would start typing a measurement; the tool keys `1` to `6`
therefore do not work from a plugin window. A chord with Ctrl (Cmd on a
Mac) that is not passed on is still stopped, so Ctrl+S in a plugin window
never opens the browser's own Save. The one exception is Copy: with text
selected in the window, Ctrl+C copies it and is neither stopped nor passed
on. At most 30 keys a second are passed on.
The usual guards apply: nothing is passed on while an input method is
composing, while a Hew dialog has the keyboard, or while a tool is taking a
typed measurement.

With focus in a text field (a `textarea`, an editable element, a UI kit
field, or an `input` that takes text) every key but Escape stays in the
page, and nothing reaches Hew. Copy, paste, select-all and undo are the
field's own.

A checkbox, a radio button, a slider, a color or file input and a
`<select>` are not text fields. With one of them focused the table above
applies as it does for a button: tool keys, Undo, Redo and the other
passed-on chords reach Hew, and Enter, Tab, the arrows and the digits
stay with the control. A slider, a radio button and a `<select>` also keep
Page Up, Page Down, Home and End, and a `<select>` single characters. Delete,
Backspace and Cut stay with any of them, as with every control.

The page is never told which keys Hew binds, and Hew never sends it a key.
Key events a page makes itself are ignored.

**macOS desktop.** There the menu bar is native and carries the Cmd chords,
so a Cmd chord typed in a plugin window goes to the native menu, not through
the table above:

- With focus outside a text field, Cmd+Z, Cmd+Shift+Z and Cmd+S act on the
  model whatever the plugin's permissions, because they are the person's
  own menu commands. Copy copies whatever text is selected in the window,
  a range kept in an editable region included, and does nothing when
  nothing is selected; it never copies from the model. Delete and Cut
  act on the model's selection when nothing in the window has the focus;
  with one of the page's controls focused the two menu items are grayed.
  Paste and Select All do nothing.
- With focus in a text field of the window, Cut, Copy, Paste, Select All,
  Delete, Undo and Redo are passed to the field and leave the model alone.
  This routing is built but has not been run on a Mac yet; a command WebKit
  will not perform in the frame will be listed here.

## Theme tokens

A plugin window follows Hew's theme. Hew sets these custom properties on
the page's root element before the first script runs and again whenever the
theme changes, with `data-hew-theme="dark"` or `"light"` and a matching
`color-scheme`. A page styled with them changes with no script of its own.

| Token | Use |
|---|---|
| `--hew-surface` | window background |
| `--hew-surface-panel` | a raised or grouped area |
| `--hew-surface-input` | text field background |
| `--hew-surface-hover` | hover wash on rows and quiet buttons |
| `--hew-text` | primary text |
| `--hew-text-secondary` | secondary text |
| `--hew-text-muted` | labels, hints, placeholders |
| `--hew-border` | ordinary borders |
| `--hew-border-strong` | control outlines |
| `--hew-border-hairline` | row dividers |
| `--hew-accent` | focus rings, links, checkmarks |
| `--hew-accent-strong` | filled primary button background |
| `--hew-on-accent` | text on `--hew-accent-strong` |
| `--hew-accent-tint` | selected-row wash |
| `--hew-accent-border` | border of a selected item |
| `--hew-accent-text` | accent-colored text on a tint |
| `--hew-danger` | destructive actions, errors |
| `--hew-warning` | warnings |
| `--hew-success` | success marks |
| `--hew-font`, `--hew-font-mono` | the interface and monospace font stacks |
| `--hew-font-size`, `--hew-font-size-small` | body text; labels and hints |
| `--hew-radius` | control corner radius |
| `--hew-space-s`, `--hew-space-m`, `--hew-space-l` | tight, ordinary and section gaps |

`hew.theme` is `'light'` or `'dark'`, and `hew.onThemeChange(fn)` calls `fn`
when it changes and returns a function that stops it. Both exist in the
background too. These names are the contract; the names Hew uses inside are
not. The page's `lang` and `dir` follow Hew's language, so lay out with
logical CSS properties.

## UI kit

Three custom elements exist in every plugin window, styled with the tokens.
Use them or write your own controls; nothing requires them.

**`<hew-button>`.** The label is its content. `variant` is `default`,
`primary` or `danger`. `disabled` stops every `click`. Enter and Space
press it.

**`<hew-field>`.** A one-line text field. Attributes `label`, `value`,
`placeholder`, `message` (a hint under the field), `disabled`, `readonly`
and `invalid`. The `value` property is the current text. `input` fires on
each edit and `change` on Enter or on leaving the field with changed text.
Escape restores the text the field had when it took focus. Methods
`focus()` and `select()`.

**`<hew-length-field>`.** A field whose value is a length. The `meters`
property is the committed length, or `null` when empty; the text is that
length in the person's units, with `~` when it is rounded. On Enter or on
leaving the field, edited text is read as `hew.units.parse` reads it: a
valid length becomes `meters` and `change` fires; text that does not parse,
or falls outside `min` and `max` (meters), sets `invalid` and changes
nothing. Leaving the field without editing never changes `meters`, so a
rounded display does not replace the exact value. `required` refuses empty
text. When the person changes their units, a field without focus shows the
new text at once and `meters` is untouched.

```html
<hew-length-field label="Kerf" meters="0.003" min="0"></hew-length-field>
<hew-button variant="primary" id="go">Pack</hew-button>
<script>
  document.querySelector('hew-length-field')
    .addEventListener('change', (e) => setKerf(e.target.meters))
</script>
```

## Files

A plugin with the `files` permission can ask the person for a place to save
a file and for files to read. It never sees a path. The formats it may use
are the ones its manifest declares in `exportFormats` and `importFormats`,
named in each call by id.

```js
const target = await hew.files.saveTarget({ suggested_name: 'parts', formats: ['csv'] })
if (!target.cancelled) await hew.files.write(target.token, csvText)

const picked = await hew.files.open({ formats: ['csv'], multiple: true })
if (!picked.cancelled) for (const f of picked.files) read(f.name, f.format_id, f.bytes)
```

These are the SDK's own wrappers, in the background only; a window asks its
background. Bytes travel beside the call, not inside it, so the plain bus
commands `hew.files.write` and `hew.files.open` cannot be used directly, and
any of the files commands wrapped in `hew.doc.transact`, or sent by a
socket client, the CLI or an agent, answers `host_capability_missing`.

**Saving.** `saveTarget` takes 1 to 8 export format ids and opens the
system's save dialog, titled with the plugin's name, or the browser's. It
answers `{cancelled: true}` or `{cancelled: false, token, format_id}`. Two
formats may share an extension; the dialog tells them apart on the desktop,
and on the web the first one named wins. `suggested_name` loses any folder
part, `..` and names Windows reserves. `write(token, data)` takes an
`ArrayBuffer` (handed over, so it is empty afterward), a typed array, or a
string written as UTF-8, and answers `{saved: true}`.

A token works once, for 5 minutes, for the plugin run that got it. It is
gone when the plugin stops, reloads or is unloaded for being idle, and when
the document is closed, replaced, reverted, or saved under a new identity.
An ordinary edit does not spend it.

**What a write guarantees.** On the desktop a write goes to a temporary
file that then replaces the target, so a write that fails leaves an
existing file exactly as it was. The new file never has execute
permission, whatever the file it replaced had. On the web a failed write is
abandoned, but the browser may already have emptied a file the person chose
to replace; where the browser has no save dialog the file is handed to it
as a download, and `saved: true` then means handed over. Without a save
dialog one click saves one file: a second `saveTarget` in the command the
click started, or after a press in a window has been used, answers
`no_user_activation` until the person acts again.

**Opening.** `open` takes import format ids and accepts the extensions they
list. It answers `{cancelled: true}` or the files, each `{name, format_id,
bytes}`, `format_id` being the first named format that lists the file's
extension. At most 16 files, 64 MiB each, 128 MiB together.

**Both dialogs need an activation** ("Activation" above), and while one is
open its command's clock is stopped ("How long a dialog may hold a
command"). Browsers add their own rule that a file dialog must follow a
click closely. So: ask for the target first, then compute, then write.

| Refusal | From | When |
|---|---|---|
| `no_user_activation` | `save_target`, `open` | the person did not just act on the plugin; in a browser, also when the browser no longer counts the click as recent enough to show its dialog |
| `request_pending` | `save_target`, `open` | a file dialog of this plugin is already open |
| `files_format_unknown` | `save_target`, `open` | a format id the manifest does not declare, or none given |
| `files_extension_refused` | `save_target`, `open`, `write` | the chosen or picked file's extension is a program's, or not one of the named formats' |
| `files_token_invalid` | `write` | the token was used, expired, belongs to another plugin, or did not survive one of the events above |
| `save_failed` | `save_target`, `write` | the file could not be written, or the chosen name already exists and the person did not confirm replacing it. The text names no path |
| `files_too_many` | `open` | more than 16 files |
| `files_too_large` | `open`, `write` | a file over 64 MiB, or a pick over 128 MiB |
| `files_quota_exceeded` | `open`, `write`, `clipboard.write_text` | the plugin would have more than 256 MiB of file and clipboard data in flight |
| `files_read_failed` | `open` | a picked file could not be read |

**Handing over a PDF.** `hew.files.viewPdf({ bytes, name })` gives the
person a PDF the plugin made. It needs no export format in the manifest.

```js
const answer = await hew.files.viewPdf({ bytes: pdfBytes, name: 'Labels' })
```

`bytes` is an `ArrayBuffer`, which is handed over and empty afterward, or
a typed array, which is copied. It is at most 64 MiB and must start with
`%PDF-`. `name` loses anything that is not a plain file name and gets the
`.pdf` extension. The call needs an activation, as `saveTarget` does.

- On the desktop Hew writes the bytes to a new file in a temporary
  folder only the person's account can read, opens it in the system's
  PDF viewer and answers `{}`. Each hand-off first deletes the files
  earlier hand-offs left there more than 24 hours ago. A person who
  wants to keep the PDF saves it from the viewer.
- On the web Hew shows the save dialog `saveTarget` shows, with the PDF
  format and the name filled in, and writes the file. A cancelled dialog
  answers `{ cancelled: true }`. Where the browser has no save dialog
  the file is handed to it as a download. Hew opens no tab.
- Shop Mode refuses it with the other files commands.

| Refusal | When |
|---|---|
| `files_too_large` | the bytes are over 64 MiB |
| `not_a_pdf` | the bytes do not start with `%PDF-`. Nothing opens and the activation is not spent |
| `request_pending` | a file dialog of this plugin is already open |
| `no_user_activation` | the person did not just act on the plugin |
| `files_quota_exceeded` | the plugin would have more than 256 MiB of file and clipboard data in flight |
| `save_failed` | the file could not be written, or on the desktop it was written and no program could open it. In the second case Hew tells the person where the file is; the plugin is not given the path |

A format's extension may not be a program's, in the manifest or in a chosen
name. The list is in "Manifest" above. Shop Mode refuses the files commands
on its grant.

## Clipboard

A plugin with the `clipboard` permission can read and replace the
clipboard's text, up to 1 MiB of UTF-8. Text only.

```js
await hew.clipboard.writeText(tableAsText)
const text = await hew.clipboard.readText()
```

A read needs an activation, and one activation buys one read. A read made
within 5 seconds of a press in the plugin's window uses that press up. A
command started from one of the plugin's actions gets one read for its whole
run; a second needs a fresh press in a window. A command therefore cannot
watch the clipboard. A write needs no activation from Hew, but Safari and
Firefox require that it follow a click of the person's.

`clipboard_too_large` is text over 1 MiB, in either direction.
`clipboard_unavailable` is the system or the browser refusing. Like the
files commands, these work only from the plugin's own background, through
the SDK.

`clipboard` works well as an optional permission: declare it in
`optionalPermissions` and call `hew.permissions.request` on the first click
of Copy. Shop Mode refuses both commands on its grant.

## Units

Lengths in a plugin's interface should read as they do in Hew. `hew.units`
is the same object in the background and in a window's page:

| Call | Answers |
|---|---|
| `hew.units.format(meters, opts?)` | the length as text in the person's format and precision, with `~` in front when it is rounded. `opts.kind` is `'length'` (default), `'area'` or `'volume'`; `opts.precision` overrides the precision; `opts.plain: true` writes it in a neutral locale with no `~`, for files |
| `hew.units.parse(text)` | meters, or `null` when the text is not a length |
| `hew.units.state()` | `{format, precision, locale}` |
| `hew.units.onChange(fn)` | calls `fn` when any of those changes; returns a function that stops it |

`parse` reads what `format` writes. A bare number is in the display format,
so `12` is 12 mm when the person works in millimeters. An explicit unit is
honored in any format: `12 mm`, `2.5m`, `5' 6"`, `3/4"`. The locale's
decimal separator and `.` are both accepted, and a leading `~` is ignored.

"The person's units" are the Units setting of the app, which is one setting
for every document and for Shop Mode. Hew sends the current values when a
plugin or a window starts and again on every change of format, precision or
language, so a table that formats in an `onChange` handler updates in place.
The `units_changed` bus event carries only the format and can lag a change
made in Settings; use `onChange`.

## Languages

A plugin ships its own translations and Hew picks among them. The
manifest names them: `"locales": { "default": "en", "catalogs":
"locales" }`.

**Catalogs.** A catalog is the file `<tag>.json` in the `catalogs`
folder: one flat JSON object of key to message.

```json
{ "name": "Part Labels", "labels.count": "{n, plural, one {# label} other {# labels}}" }
```

A file is at most 2 MiB and holds at most 5,000 messages. A key is 1 to
128 characters and a message at most 4,000. A file that is not a flat
object of strings, or breaks one of those limits, is ignored whole, and
the plugin's console says `Catalog de.json ignored: <reason>.` A file
over 2 MiB may be left out with no line. A package never fails to
install because of what a catalog holds; the folder only has to exist
and hold a file.

**The chain.** For each plugin Hew builds a chain of language tags, in
this order, keeping only the tags that have a usable catalog and
dropping repeats:

1. the plugin's own choice, set with `hew.i18n.setLocale`;
2. Hew's language, by exact tag (`pt-BR`);
3. Hew's language, by its first part (`pt`);
4. the manifest's `locales.default`.

A plugin with no `locales` has an empty chain. Hew rebuilds the chain
when its own language changes and when the plugin changes its choice,
with no reload: menus, the native menu, print rows and an open sheet
redraw.

**Manifest text.** Every text in the manifest that a person reads may be
`{ "$t": key }`. Hew shows the message under that key from the first
catalog in the chain that has it, as written. Hew does not run a
manifest text through MessageFormat, so a label takes no arguments. When
no catalog in the chain has the key, the text is:

| Text | Shown when the key is missing |
|---|---|
| the plugin's `name` | the plugin's id |
| an action, toolbar, window, format, print page or sheet label or title | that entry's `id` |
| an option field's `label` | the field's `id` |
| a choice's `label` | the choice's `value` |
| `description`, `activationReason` | nothing |
| a command's `label` | the command's full name, `<plugin-id>.<id>` |

A per-locale text `{ "en": "...", "de": "..." }` shows the entry under
the chain's first tag, else under Hew's language, else under `en`, else
under the first key in code-point order.

**Two places always use the plugin's English or default text**, whatever
language Hew or the plugin is in. A `$t` key there resolves from the
`en` catalog, then from the `locales.default` catalog.

- The consent sheet, which appears before the plugin is installed.
- A command's `label`, which Hew shows in Undo and Redo, in the Changes
  panel and in the strip that shows while the command runs. Hew stores
  the label with the change, so it cannot follow a later change of
  language.

**In the plugin's code.** `hew.i18n` is the same object in the
background and in a window's page.

| Member | What it is |
|---|---|
| `hew.i18n.locale` | the first tag of the chain, or `null` when the chain is empty |
| `hew.i18n.chain` | the chain |
| `hew.i18n.t(key, vars?)` | the message under `key`, formatted as ICU MessageFormat with `vars`. The messages are the chain's catalogs merged, the first in the chain winning. Answers the key itself when no catalog has it or the message does not format. Never throws |
| `hew.t` | the same function as `hew.i18n.t` |
| `hew.i18n.setLocale(tag)` | keeps `tag` as this plugin's language, first in its chain; `null` clears the choice. Rejects a tag that is not well formed |
| `hew.i18n.onChange(fn)` | calls `fn` after the chain or the messages change; returns a function that stops it |

`hew.locale` is still Hew's own language, not the plugin's.

A message with bad MessageFormat syntax costs only itself: `t` answers
its key and the rest of the catalog works.

`setLocale` calls the bus command `hew.i18n.set_locale { locale }`, where
`locale` is a tag or `null`. It needs no permission and works in Shop
Mode. A well-formed tag is at most 35 characters; anything else is
refused as invalid params. Hew keeps the choice in the plugin's own
storage under the key `hew.i18n.locale`, so it survives a restart, an
update and a rollback, and goes when the plugin is uninstalled. A tag
with no catalog is kept and stays out of the chain. A window's page
reaches the command through its background, so the background has to be
running.

Plugin text outside the manifest and `t`, such as a page item's text or
a sheet row's label, is whatever the plugin returns. The `count`, `page`
and `rows` commands receive `locale`, the first tag of the chain, or
Hew's language when the chain is empty.

How Hew's own plugin screens are translated is in `docs/LOCALIZATION.md`, "Plugin text".

## Print pages

A plugin adds pages to the Print dialog by declaring a page set in
`contributes.printPages` and answering two commands: `count` says how
many pages the set has, and `page` describes one page as shapes, text
and images. Hew draws them in the preview, the system print and Save PDF
through the path its own pages use.

```json
"printPages": [{
  "id": "labels",
  "label": { "$t": "labels" },
  "count": "labels.count",
  "page": "labels.page",
  "area": "paper",
  "orientation": "portrait",
  "options": [
    { "id": "columns", "kind": "select", "label": { "$t": "columns" }, "default": "3",
      "choices": [
        { "value": "2", "label": { "$t": "columns_2" }, "limits": { "start": { "max": 16 } } },
        { "value": "3", "label": { "$t": "columns_3" } }
      ] },
    { "id": "start", "kind": "number", "label": { "$t": "start" }, "min": 1, "max": 24, "default": 1 }
  ]
}]
```

Each set is a checkbox in the Print dialog's "More pages" section,
below the Include row that holds "Cut list page". It reads "<label>
(<plugin name>)", with its option fields under it while it is checked.
The same rows appear in Shop Mode's print sheet. The headless `hew.print.pdf`
command and the MCP tool `hew_print_pdf` leave plugin pages out.

### The two commands

Both are entries in `contributes.commands` with class `read_only`. Hew
sends exactly the keys below. A command's schemas are closed, so its
`params` schema has to list every one of them and its `result` schema
has to describe the result. A schema that leaves a key out fails every
call, and the set shows as unavailable with the reason in the plugin's
console. `plugins/examples/part-labels` has working schemas to copy.

```
count  params { paper:   { w, h },         // mm, as oriented
                area:    { x, y, w, h },   // mm from the paper's top-left
                options: { <field id>: boolean | string | number },
                locale:  string }
       result { pages: integer }           // 0 to 200

page   params the count params plus { index: integer }   // from 0
       result { items: Item[] }
```

`area` is the rectangle the page is meant to fill. For a set declared
`"area": "drawing"` it is the page's drawing rectangle, and Hew adds its
title block and the "Page N of M" line when the title block is on, as
it does on cut-list pages. For `"area": "paper"` it is the whole sheet,
`{ x: 0, y: 0, w: paper.w, h: paper.h }`, and Hew draws nothing else on
the page. Use `paper` for label stock, which is positioned from the
paper's edge.

`options` holds every option field of the set by id. A `length` is in
meters. An absent `default` is `false` for a `check`, the empty string
for a `text`, the first choice for a `select`, and `min` or 0 for a
`number` or `length`. Hew never sends a value the manifest rules out: a
number is clamped to `min` and `max` when the field loses focus, an
emptied field goes back to its default, and a text is cut at 1,024
characters. Where a selected choice has `limits` for the option, the
range is the narrower one ("Limits that follow a choice").

`paper` is the sheet as the job prints it. A set that declares
`orientation` gets that orientation while it governs the job
("Orientation"); any other set gets whatever the job uses and has to
lay its pages out on it.

These params will not grow. A new key would break every plugin with a
closed schema, so a later need gets a new manifest field instead.

### Orientation

A set with `"area": "paper"` may declare `"orientation": "portrait"` or
`"landscape"`. While such a set is checked and not stopped, the whole
job prints in that orientation, whatever the person's Orientation
setting says: Hew's drawing pages, the cut-list pages and every other
set's pages are planned on the same paper, and `paper` in `count` and
`page` is that paper. A job never mixes orientations. `orientation` on
a `drawing` set is refused at install, because such a page shares Hew's
page layout.

One set governs. When several checked sets declare `orientation`, the
first in row order (plugin id, then manifest order) that is not stopped
governs. A set that is unavailable still governs, so the paper does not
turn when a call fails. Each other set that declares a different
orientation receives the governed paper, and its row says "Prints in
portrait, set by <label> (<plugin name>)" with the governing set's
name.

The person sees the lock. In the Print dialog the Orientation control
shows the governed value, every choice is disabled, and "Set by <label>
(<plugin name>)" stands under it. Shop Mode's print sheet has no
Orientation control and shows "Portrait, set by <label> (<plugin
name>)" or "Landscape, set by …" above the plugin rows. The person's
own Orientation setting is not rewritten and applies again when no set
governs.

A set takes over the orientation the moment it is checked. It may get
one request on the old paper first; Hew drops that answer and asks
again on the new paper.

On Windows the system print dialog decides the orientation of a
printed job, as it does without plugins. Save PDF follows the governed
orientation on every platform.

Paper size stays the person's choice. A set cannot ask for A4 or
Letter.

### Limits that follow a choice

A choice of a `select` may carry `limits`, which narrow a `number` or
`length` option of the same set while that choice is selected. In the
example above, choosing 2 columns caps `start` at 16; with 3 columns
`start` keeps its own `max` of 24. The manifest rules are under "Actions,
toolbars, menus, windows, formats, print pages and sheets".

The option's effective range is its own `min` and `max`, each replaced
by the limit's where the selected choice gives one. A `limits` entry may
give only `min` or only `max`; the other bound stays the option's own.

- The field shows the effective range, and a typed number is clamped to
  it when the field loses focus.
- Changing the `select` re-clamps the dependent field at once and asks
  the set again, as any option change does.
- Hew never sends a value outside the effective range.
- Hew keeps the value the person entered. With `start` at 20, choosing
  2 columns sends 16; choosing 3 columns again sends 20.
- A saved `select` value that is no longer a choice falls to the
  select's default, and the limits of the default apply.

`limits` has no `step`. Keep every limit on the option's `step` grid:
a clamped value is the bound itself, and Hew does not round it to a
step.

Both `orientation` and `limits` are refused as unknown keys by
v1.6.0-pre.2 and earlier, and Hew does not gate them by version on its
own. A plugin that uses either sets the manifest's `hew` range to the
first build that accepts them, naming the pre-release
(`">=1.6.0-pre.3"`).

### Items

Coordinates are millimeters from the top-left of the paper, x to the
right and y down, whatever the set's `area` is.

```ts
type Item =
  | { kind: 'line'; x1; y1; x2; y2; width: number; gray?: number; dash?: number[] }
  | { kind: 'rect'; x; y; w; h; fill?: number; stroke?: number; width?: number }
  | { kind: 'text'; x; y; size: number; text: string; gray?: number;
      bold?: boolean; align?: 'left' | 'center' | 'right'; rotate?: number }
  | { kind: 'path'; d: string; fill?: number; stroke?: number; width?: number }
  | { kind: 'image'; x; y; w; h; png: string }   // base64, no data: prefix
```

- `gray`, `fill` and `stroke` run from 0 (black) to 1 (white). A value
  outside that range is clamped. `gray` defaults to 0.
- A `rect` or `path` is filled when `fill` is present and stroked when
  `stroke` is present, at `width` (default 0.2). With neither it is
  stroked black.
- `width` and `size` are millimeters. `dash` is on and off lengths in
  millimeters; a list with no entry above zero draws a solid line.
- A text's `y` is its baseline and `x` its anchor for `align` (default
  `left`). `rotate` is degrees clockwise about the anchor. A plugin
  cannot measure text; estimate widths as Hew's own pages do.
- `path.d` is SVG path data with the commands `M L H V C Q Z` and their
  lowercase forms. Arcs (`A`) and the smooth forms (`S`, `T`) are not
  accepted. An empty `d` draws nothing.
- A `rect` with a negative `w` or `h` is drawn from its other corner,
  and one with a zero side draws nothing. An `image` needs `w` and `h`
  above zero.
- A PNG's transparency is flattened onto white.

An item that reaches past the paper is clipped at the paper's edge. The
items of a `drawing` page may reach outside `area`; only the paper
clips.

In Save PDF a plugin's text is written the way the text of Hew's own
pages is. Latin, Greek, Cyrillic and Arabic text uses the embedded fonts
and can be selected and searched. In the desktop app, Japanese text is
drawn from a Japanese font installed on the machine and can be selected
too; Chinese text uses that font, with Japanese character forms. Text
no font covers (Hebrew, Korean, Thai, all Japanese in the web app, and
Japanese on a desktop with no usable Japanese font) is drawn as an
image: it prints correctly and cannot be selected.

### Limits

Hew checks every `page` result before it draws anything.

Text is cut to fit. A `text` item's text is cleaned (control and
invisible characters removed, runs of whitespace made one space) and, if
it is still over 200 characters, cut to 200 with an ellipsis at the end.
The set stays ready, and the plugin's console gets a line such as
`labels: page 0: item 12: text cut to 200 characters`. A text that is
empty after cleaning is left out. Characters are counted as code points.

Everything else is hard. One page that breaks one of these makes the
whole set unavailable, with a console line naming the set, the page, the
item and the limit:

| Limit | Value |
|---|---|
| pages in a set | 200 |
| one `page` result | 900,000 characters of JSON |
| items on a page | 2,000 |
| numbers | finite |
| `size` | 1 to 100 |
| `width` | 0.05 to 20 |
| `dash` | at most 8 numbers, none negative |
| `d` | 16,384 characters, 2,000 segments, well formed (the line gives the position where it stops making sense) |
| `png` | 262,144 characters of base64, a real PNG, 1,000,000 pixels |
| images on a page | 8 |
| `kind`, `align`, `bold`, a missing or mistyped key | must be as the type above says |

A reply over the transport limit of 1,000,000 characters never reaches
the check and counts as a failed call.

### What the person sees

A checked set is in one state at a time, and its row says which.

| State | The row says | Print and Save PDF |
|---|---|---|
| pending | "Getting pages…" | disabled, with "Waiting for <label> from <plugin>" under the buttons |
| ready | "n pages", or "No pages" for a count of 0 | enabled |
| unavailable | "<plugin> could not make these pages" | enabled; the set adds no pages |
| stopped | the row is disabled, with "This plugin stopped working" or "This plugin is blocked and cannot run now" | enabled; the set adds no pages |

A set is pending from the moment it is checked until `count` and every
`page` have answered. Hew's own pages preview meanwhile. No failure
shows a toast: the row is where the person reads it, and the console is
where the author does.

Plugin pages come after the cut-list pages, ordered by plugin id and
then by the manifest's order. With "Each Scene" they appear once, after
every scene's pages. Ready pages count in "Page N of M" on every page.
All pages of a job share one paper size and one orientation. A checked
set that declares `orientation` sets it for the whole job
("Orientation").

**Drawing pages.** While at least one checked set is not stopped, the
dialog shows a "Drawing pages" checkbox. It starts off while a
whole-paper set is checked and not stopped, and on otherwise. A
whole-paper set is one with `"area": "paper"`, with or without
`orientation`, and one whose pages are unavailable still counts.
Reason: label stock in the printer makes each drawing page a wasted
sheet.

Off, Hew leaves its drawing pages out of the preview, the print and the
PDF, numbers the remaining pages from 1, treats an orientation of Auto
as portrait unless a set governs the orientation, and prints even from
an empty model. Cut-list pages are not drawing pages: they follow the
"Cut list page" box, which has its own rule below. If no page remains,
Print and Save PDF are disabled with "Nothing to print". Ticked, the
box adds the drawing pages in the job's orientation.

The person's tick or untick holds until the dialog closes, or until the
answer to "is a whole-paper set checked and running" changes: checking
or unchecking the last such set, or its plugin stopping or coming back,
returns the box to its start value. The box is not remembered between
openings. When no checked set is running the box is hidden and the
drawing pages print.

**Cut list page.** Hew's cut-list page is the one page it makes that is
not a drawing page, and on label stock it is a wasted sheet too. While
a whole-paper set is checked and not stopped, the "Cut list page" box
in the Include row shows unticked, whatever the person's saved setting
is. Ticking it adds the cut-list pages to this job, in the job's
orientation, after the drawing pages and before the plugin pages. That
tick holds exactly as long as a "Drawing pages" tick: until the dialog
closes, or until the answer to "is a whole-paper set checked and
running" changes. The two boxes are independent, and neither tick is
remembered between openings.

The saved "Cut list page" setting is never written while a whole-paper
set holds the box. When no whole-paper set is checked and running, the
box shows the saved setting again and a tick is saved as before. A
drawing-area set alone does not change the box. The box has no hint
saying why it is unticked.

With "Drawing pages" off, the box unticked and a set that gives no
pages, nothing remains and the dialog reads "Nothing to print". Ticking
either box clears that, unless the model has no parts: a cut list with
no rows adds no page.

Shop Mode's print sheet has no "Cut list page" box. While a whole-paper
set is checked and running there, the cut-list page is left out; to
print it from Shop Mode, uncheck the set. With no such set, the sheet
prints cut-list pages from the saved setting.

A plugin written for v1.6.0-pre.2 sees both rules without a manifest
change: checking its whole-paper set no longer starts with the drawing
pages on, or with the cut-list page on for a person who had saved that
setting. A plugin cannot ask whether either kind of page is in the job.

Hew remembers which sets are checked and their option values, per
browser or per desktop install, and shares them between the editor and
Shop Mode. They outlast the plugin's removal.

### When Hew asks

Hew calls `count`, then `page` for each index in order, when the dialog
opens with the set checked and again, 300 ms after the last change, when
any of these changes: an option value; the paper, orientation, margin or
title-block setting; the display units; Hew's language or the plugin's
own; the plugin coming back from stopped. An answer to an older ask is
dropped. The dialog is modal, so the model cannot change while it is
open, and a plugin reads the model fresh each time the dialog opens.

How Hew calls a plugin's command for itself, here and for a sheet:

- The command must be `read_only`. Hew does not call a `mutating` one;
  it writes a console line and the set or sheet is unavailable.
- While another command holds the document, Hew waits and tries again
  every 500 ms. The set stays pending.
- A plugin that is idle or unloaded is started for the call.
- A command that passes its `timeout_ms` stops the plugin, as any
  command does. The person sees the "stopped working" notice once, and
  Hew does not start the plugin again until it is turned off and on in
  Library > Plugins.
- Every failure writes one console line naming the command and the
  reason, at most once every 10 seconds for the same one.

### The document's name on a page

`hew.meta.documents` answers one entry for the document a plugin is
working on: `{ id, title, dirty, document_id, path }`. `title` is the
name Hew's title bar shows. For a saved document that is the file name
with its extension, `Cabinet.hew`; strip the extension for a heading.
For one never saved it is "Untitled" in Hew's language, or the name of
the file it was imported from. `path` is present only with
`documents.save`.

## Shop Mode sheets

A sheet is a list a plugin supplies and Hew draws in Shop Mode, in the
Parts sheet's place. The plugin declares it in `contributes.sheets` and
answers one command with the rows.

```json
"sheets": [{ "id": "list", "title": { "$t": "list" }, "rows": "rows", "onRow": "tap" }]
```

Each sheet of each enabled plugin is a row in Shop's document menu,
"<title> (<plugin name>)", shown while a document is open. Choosing it
opens the sheet at half height with the title, the plugin's name, a
summary line and a close button. One plugin sheet is open at a time.
Closing it, or opening another document, brings the Parts sheet back as
it was. The editor draws nothing for `contributes.sheets`.

Shop Mode's Plugins sheet installs from the list and from a file.

### The rows command

`rows` is a `read_only` command with closed schemas that list every key
below.

```
rows   params { locale: string }
       result { peek?: string,
                empty?: string,
                sections: [ { id: string, title: string,
                              rows: [ { id: string, label: string,
                                        detail?: string, qty?: integer,
                                        entity?: string } ] } ] }
```

`peek` is the summary line in the header; without it the header reads
"n rows". `empty` is shown when there are no rows; without it the sheet
reads "Nothing to show". A `qty` above 1 shows as "×n" before the
detail. There are no icons, collapsible sections or HTML in a sheet.

Text is cut to fit, with an ellipsis, after the cleaning every plugin
text gets: `peek` at 40 characters, `empty` at 120, a section `title`
and a row `label` at 64, `detail` at 120. The list still shows, and the
plugin's console gets one line per field that was cut. A part's name
can be longer than 64 characters, so a plugin may pass names through as
they are.

The structure is hard. Any of these makes the sheet read "<plugin>
could not make this list", with the reason in the console: more than 50
sections or 2,000 rows in all; a section or row id that is empty, over
64 characters, or used twice in the sheet; a `qty` that is not a whole
number of at least 1; a wrong type; a key not listed above.

While Hew waits for the rows the sheet reads "Getting list…". If the
plugin stops while its sheet is open, the list is replaced by the "could
not make this list" line, close still works, and the sheet's menu row is
disabled until the plugin runs again.

### Rows that name a part

A row with `entity` set to a public entity id, as the query commands
return it, behaves as a row of the Parts sheet when the id names an
object, a group or an instance in the document. A tap selects the part
and zooms to it, a long press isolates it, and the eye at the right
hides and shows it. The eye and the dimmed look follow what is hidden in
Shop, whichever control hid it.

A row with no `entity`, or one that names nothing of those kinds, is a
plain row with no eye. Tapping a plain row calls the sheet's `onRow`
command, when the manifest declares one, with `{ sheet, section, row,
kind: "tap" }`, the three ids being the sheet's and the ones the plugin
returned. Hew ignores the result. `onRow` is never called for a row that
names a part, and like `rows` it must be `read_only`.

### When Hew asks

Hew calls `rows` when the sheet opens, when the display units or the
plugin's language chain change, and when the plugin calls
`hew.ui.sheet.refresh { sheet }` with the sheet's id from the manifest.
Asks are spaced 300 ms apart, and the rows on screen stay until the new
ones arrive. Shop Mode shows one document and cannot change it, so
nothing else triggers an ask. The rules under "When Hew asks" in "Print
pages" for how Hew calls a command apply here too.

`hew.ui.sheet.refresh` needs no permission and works in the editor and
in Shop Mode. It answers `{}` when the manifest declares the sheet,
open or not, and refuses `unknown_sheet` otherwise. An `onRow` handler
that changes what the list should say calls it to have the change
shown.

Plugin windows are still refused in Shop Mode
(`not_available_in_shop`); the sheet is the plugin's face there.
`hew.ui.ask` works.

## Permissions

A plugin's permissions become its grant (HEW_API.md §10), which the
dispatcher enforces on every envelope, inside transactions too. A
permission the manifest does not declare is a `-32001` refusal from the
bus, never a UI-only gate.

| Permission | What it lets a plugin do |
|---|---|
| `model.read` | read the model: queries, attributes, scenes and library listings, snapshots and line drawings, `hew.print.pdf` |
| `model.write` | change the model: every modeling command, scene edits, undo and redo |
| `attributes.write` | write attributes under the plugin's own id and names below it |
| `attributes.write:<ns>` | also write under `<ns>` (a reverse-DNS name, never `hew` or `hew.*`); satisfies `attributes.write` for the command check |
| `view` | move the camera, zoom, change display units; read and change the selection, hide and show, isolate, frame (and hear `selection_changed`, `tool_changed`) |
| `documents.save` | save, export, and import the bound document, and see document paths |
| `documents.discard` | close or revert the bound document |
| `documents.other` | reach documents other than the bound one: attach to them, address them per request, open and create documents, raise windows |
| `files` | the file pickers (with the commands that add them) |
| `clipboard` | the clipboard (with the commands that add it) |
| `library` | insert into, save to, and edit the Hew Library |

There is no network permission. A `network:` line, required or
optional, is refused as `unknown_permission` when a package is staged
(`network:*` is `permission_too_broad`; the catalog check reports
`plugin_network`). The parser alone still accepts the name, so that an
install made by an earlier build reads. A stored `network:` grant is
dropped when its record is read, with the log line "plugin <id>:
dropped a stored network permission grant", and nothing grants one.

`all` is not a manifest permission; it marks first-party connections.

**Ceiling.** A plugin's grant runs at the `app` ceiling if it holds
`view`, any `documents.*` permission, `files`, or `clipboard` (all
live-host effects), and at `core` otherwise. A grant never reaches a
command outside its ceiling, whatever it holds.

**Per-command permissions.** Every command in the registry declares the
one permission it needs; the full list is the `Permission` line of each
entry in [API_REFERENCE.gen.md](../API_REFERENCE.gen.md), and HEW_API.md
§10 summarizes it. `always` marks the handshake, attaching to the bound
document, `hew.meta.capabilities`, the transaction container, the event
subscriptions, and `hew.permissions.request`, which
every grant reaches.

**Also enforced for every plugin:** the plugin's grant is bound to one
document (the envelope `document` member, attaching elsewhere, and the
`document` parameter of `hew.doc.close`, `revert`, and `focus` need
`documents.other`); `all` is never honored on a plugin's grant; parameters that name a file on disk are refused
(`path_not_granted`); attribute writes outside the plugin's namespaces
are refused (`attr_namespace_not_granted`). HEW_API.md §10 and §8 have
the exact shapes.

### Optional permissions

`optionalPermissions` are granted later, at the
person's say, two ways:

- **In Library > Plugins.** The person grants one, or takes one back,
  with a switch for each optional permission on the plugin's Details page
  (Overview). Granting asks first (the desktop app's own confirmation
  through `plugin_set_grant`, where a no leaves the switch off quietly and
  `confirmation_open` is a plain notice; on the web a sheet, the consent
  sheet in its grant mode, titled "Allow more for this plugin?", whose
  lines come from the kernel's `plugin_grant_lines` and never from
  TypeScript, with Cancel focused, Enter accepting nothing and "Allow" the
  yes); taking back asks nothing. The switch shows the stored record, not
  the click. The web store's `setGrant(id, grant, optional)` only writes,
  under the store lock, refusing names the manifest does not declare
  (`unknown_permission`), and answers with the record as stored. The same
  sheet, `decideGrant(id, add)` in `app/src/plugins/grantSheet.tsx`, is what
  a running plugin's `hew.permissions.request` shows on the web, over the
  document window; it refuses `plugin_changed` when the record moved while
  the person decided.
- **When the plugin asks.** `hew.permissions.request {permissions,
  reason?}` (HEW_API.md §7) from the plugin's own connection. Every name
  must be one of the manifest's `optionalPermissions`
  (`permission_not_requestable` names the others). The plugin must ask
  right after the person acted on it: a press in one of its windows, or
  a click on one of its actions ("Activation" under "Windows" above;
  `no_user_activation` otherwise). In tests the harness can stand in for
  the act (`__hew_test.plugins.activate(id)`). A request still waiting when the
  plugin stops or reloads is dropped with it: the next run is not told
  `request_pending`, and its answer goes nowhere.
  One request at a time (`request_pending`); after the person says no,
  a minute of `request_declined` in that window (each window's host keeps
  its own minute, so the same plugin in another document window may ask
  at once; a reload of the plugin in the same window does not reset it);
  names the plugin already holds are answered at once, without asking. Shop Mode refuses every request
  `not_available_in_shop`, before anything else. While the person
  decides, the clock of the command the request was made in is stopped,
  for at most 5 minutes; past that the request is refused
  `request_declined` and the clock runs again. The question stays on the
  screen, though: if the person then says yes to it, the permission is
  granted after all, and the plugin learns of it the way it learns of a
  grant made in Library > Plugins (`{t: 'grant'}`, `hew.plugin.grant`,
  `hew.lifecycle.on('grant', fn)`), not from the request it was already
  told no to. No minute of refusals follows a request that ran out of
  time. Only a running plugin's
  own connection is answered: any other caller (a socket client, an
  agent, a connected app) gets `host_capability_missing`.

**What a plugin can rely on.** A grant that only adds optional
permissions reaches the running plugin in place: its connection holds
the new grant from the next call on (inside the command it is serving
too), the realm receives `{t: 'grant'}` and `hew.plugin.grant` changes,
`hew.lifecycle.on('grant', fn)` handlers run with the new grant, and
events the old grant refused at `hew.events.on` are asked for again. A
yes to `hew.permissions.request` is applied before the answer arrives,
and the answer, `{granted}`, lists the names asked for that the plugin
now holds.

Taking a permission back restarts a plugin that is running or starting:
it reloads at once under the narrower grant (`unload` `reload`), whatever
it was installed from, and calls that need the permission are then
refused `-32001` as for any permission not held. A plugin that is not
running takes the new grant and stays as it is. One that never started,
or was unloaded for being idle, starts with its next command as before,
and one that starts with Hew is not started by the change. A crashed
plugin stays crashed across every change of grant, a granted permission
included. A new version reloads a running plugin and starts a crashed one
again.

## Installing

Installing is a person's job, done in the Library window on its Plugins
side (Library > Plugins). A plugin that is turned on runs in a sandbox in
each document window ("How a plugin runs" below).

### Where plugins are managed

The Library window has a switch with two sides, Library and Plugins. The
Plugins side lists what is installed and what is on the Hew plugin list,
and installs, updates, turns on and off, rolls back and removes plugins.
The window opens on Library unless it was asked for Plugins. Three things
ask for Plugins, all through the command `open-plugins`:

- "Plugins" in the Window menu, under "Library";
- "Plugins" in the command palette;
- the "Manage plugins…" button in Settings > Plugins.

The command has no keyboard shortcut.

Settings > Plugins manages nothing itself. It shows how many plugins are
installed, how many are turned on and how many have an update, the "Manage
plugins…" button and, on the desktop, the "Developer mode" switch. The
switch that stops Hew checking the plugin list by itself is "Check for new
and changed items" in Settings > Library.

**Which windows may call the shell.** On the desktop every plugin command
first checks the label of the window that called it:

| Window | May call |
|---|---|
| a document window (`main`, `main-<n>`), Settings (`settings`) | every plugin command |
| the Library window (`library`) | the commands that manage plugins, and `plugin_storage_get` for the key `hew.i18n.locale` |
| any other window | nothing |

The commands that manage plugins are the ones that list, pick, stage,
confirm, turn on and off, grant, roll back and remove a plugin, the Hew
plugin list commands, developer mode, the developer-folder review and
request, and the reads of a plugin's files, console and activity. The one
storage read gives a row the language a plugin chose for itself, so its
name and description read the same in the Library as they do in a document
window. The Library window is refused every other storage key and the
storage writes, deletes and listing, as well as files, the clipboard,
PDFs and host presence. A refusal is `window_not_allowed`, "Plugins can be
managed only from a model window, Settings or the Library."

**An agent cannot install or manage plugins.** No bus command, `hew-cli`
subcommand or MCP tool installs, changes or removes one. In a desktop
build the shell answers five bus commands itself, and none
completes anything that manages a plugin: `hew.plugin.list`,
`hew.plugin.activity` and `hew.plugin.console` read, `hew.plugin.dev` only
asks the app to show a
request ("Developer mode and folder plugins" below), and
`hew.plugin.reload` only asks the windows to reload a developer-folder
plugin that is already running ("Plugin data" below). A plugin package is never opened by File ▸ Open or by dropping
it on the window, and Hew registers no `.hewplugin` file type or link handler. A dropped package, one passed on the command line, one handed to a running instance and one opened from the Finder show the notice "Plugins are installed from the Library." with an Open Plugins action, and stage nothing (`shells/tauri/src-tauri/src/plugins/package_notice.rs`). The doors are Library > Plugins and, in Shop Mode, the Plugins
sheet, both through `app/src/plugins/installer.ts`.

### What can be installed

| Tier | Sources |
|---|---|
| Desktop | a plugin on the Hew plugin list; a `.hewplugin` file, or (with developer mode on) a developer folder, each chosen with the native picker |
| Web | a plugin on the Hew plugin list; a `.hewplugin` file chosen in a file input ("From file…" under Install…), or a copy of a folder chosen with the browser's folder picker where it has one |
| Shop Mode | a plugin on the Hew plugin list that has something for Shop Mode, or one such a plugin requires; a `.hewplugin` file |

"The Hew plugin list" below covers the first source.

**A folder on the web is a copy.** There is no developer mode and no
live folder on the web. Where the browser has a folder picker
(`showDirectoryPicker`; Chromium-based browsers), Install… offers "From
folder…": the page walks the picked folder under the package reader's
own name rules (printable ASCII; none of `\ : < > " | ? *`; no segment
ending in a dot or a space; no Windows device name; no two names equal
ignoring case; paths up to 1,024 bytes) and caps (4,096 files, 32 MB in
one file, 64 MB in all, the zip's own headers counted), measured on the
sizes the browser reports before a byte is read, so an oversized folder
is refused without being read into memory. The walk itself is bounded:
every entry it visits, directories included, counts against the 4,096
cap, and nesting deeper than 512 levels (all a 1,024-byte path can hold)
is refused, both as `package_too_large`, so a tree of empty folders or a
listing that never ends is cut off. A file whose size changed between
the measure and the read is refused `package_unreadable` before its
bytes are read, and the bytes are read through a stream with a running
count that stops at the measured size, so a file that lies about its
size is never held beyond that cap. The
files are written into a stored zip in memory
(`app/src/plugins/storedZip.ts`) and passed through the same package
path as a file, so the kernel's reader judges the result as it judges
any package, then the ordinary consent sheet. It is recorded as a file
install named after the folder (`{kind: "file", name: "<folder>"}`),
with an `origin: "folder"` field in the stored record only; the kernel
reader ignores the field, the app reads it back, and the row says
"Copied from a folder" with the cleaned name set apart on its own line.
Nothing is read from the folder again: to take a change, pick it again.
The browser's picker does not show symbolic links, so the page cannot
refuse one; it reads what the link points to.

A package is a zip whose entries are all stored with no compression
(`zip -0 -r ../tool.hewplugin .` from inside the plugin folder), with
`hew-plugin.json` at its top level. The reader refuses a compressed
entry (`package_not_store_only`); a path that is not plain ASCII, is
absolute, has a `.` or `..` or empty segment, a backslash, a `:`, a
segment ending in a dot or a space, or a Windows device name
(`package_path_invalid`); two entries that are equal after case folding,
a repeated name, or a symbolic link (also `package_path_invalid`); more
than 4096 entries, 32 MB in one file, or 64 MB in all
(`package_too_large`, measured on the bytes read); an action icon over
64 KiB (also `package_too_large`); and a manifest that names a `main`,
`icon`, `agent.notes`, `locales.catalogs`, action icon or window `html`
the package does not hold (`manifest_file_missing`). An id that starts `org.hew3d.`
is kept for plugins Hew publishes and is refused from a file or folder
(`reserved_id`); a `hew` range the running Hew is outside
(`hew_version_unsupported`), a `requires` entry that is not installed in
a matching version (`dependency_missing`), or one that would make a cycle
(`dependency_cycle`) refuse the install before the sheet appears.

A folder install reads the folder in place, so its files can change
after the install; the sheet says so.

### The Hew plugin list

The Hew plugin list is one file, `plugin-list.json`, that the
`hew3d/catalog` repository's build publishes. Hew reads it from
`https://raw.githubusercontent.com/hew3d/catalog/data/plugin-list.json`.
The file names every listed plugin, up to ten versions of each, and for
every version its source, the commit it was read at, the package's path,
SHA-256 and size, what it asks for, and a status. It also carries the
blocks. Packages stay on the author's host; Hew hosts none. The types
and the parser are `plugin_host::index`, and the catalog's README
describes how the file is built.

**Hew installs the version the list recorded, not what the author's
source holds now.** A package is fetched from its recorded place (for a
git source, at the recorded commit), capped at the recorded size, and
refused when its size or SHA-256 differs (`install_hash_mismatch`) or
when its own manifest names another id or version
(`install_entry_mismatch`). It then goes through the same package reader,
consent sheet and, on the desktop, native confirmation as a file. Only a
version with the status `ok` that no block names is ever installed; a
`held` version waits for a catalog maintainer and Hew ignores it.

**One function decides what a plugin's row offers**,
`plugin_host::index::offer`, from the list, the running Hew and the
installed records:

| Offer | When | The row or card shows |
|---|---|---|
| `install` | not installed, and a version this Hew can run has its requirements met | Install |
| `update` | installed, and a higher such version exists | "Update to <version>" |
| `replace` | the installed version is blocked and another can be installed | the blocked line and "Install <version>" |
| `blocked` | a block names the plugin, or the installed version with nothing to replace it | the blocked line |
| `needsHew` | not installed, and no version runs on this Hew | Install disabled, with the Hew it needs |
| `needsPlugin` | the version requires a plugin that is not installed, is the wrong version, or is blocked | disabled, naming what to install first |
| `current` | installed and nothing higher can be installed | nothing, or "Version <v> needs a newer Hew." |
| `unlisted` | installed from the list, and no longer on it | "No longer on the Hew plugin list." |
| `unreadable` | the installed copy does not read | Install disabled; remove it first |
| `folder` | the id is on the list and its installed copy is a developer folder | "Installed from a developer folder", no button |

A developer-folder plugin gets no update offer, and on the web neither does a
copy installed from a folder. When the list names the same id, the Hew plugin list view keeps its
row with the `folder` offer, counts it as installed, and leaves it out of
the Not installed chip; the host adds no `installed` entry for it. The list never installs a
version lower than the installed one, except to replace a blocked one;
a file install still can.

**A press on Install adapts before it refuses.** Staging takes an id and
a version, works the offer out again from the cached list, and stages
what the offer names now, even when that differs from the version the
row showed; the consent sheet names the version. It refuses
`install_blocked` when the id is blocked and `install_not_on_list`
("This version is no longer available.") when nothing is left to
install or the package's host answers 404 or 410. Library > Plugins and the Shop
Mode sheet answer `install_not_on_list` with one request for the list,
whatever the check-sources setting says, and compare the plugin's offer
before and after it. An offer that changed and can be installed is
staged once more, and only once. If the offer is the same, or the
request failed, the button is disabled with "This version is no longer
available." for that id and version, until a later list changes the
offer or the person presses Refresh; a second press never fails the way
the first did.

**A block turns an installed plugin off.** For every installed plugin
that is not a developer folder (on the web, a copy installed from a
folder counts as one), a matching block is written into its
record as `blocked: {reason, link?, version?}`, and removed again when
the list drops the block. A blocked plugin does not run (reason
`blocked` under "Not startable"), cannot be turned on, takes no grant
change, and is not rolled back to (`install_blocked` for each); turning
it off and removing it still work. Library > Plugins shows "The Hew plugin list
blocked this plugin: <reason>" with the block's link, and a new block
is announced once with the toast "Hew turned off <name>." and the
reason (`hew.plugin.blocked-announced` in `localStorage` remembers it,
once the toast is on screen; Shop Mode, with one toast slot, shows its
block and update notices one after another). Picking the `.hewplugin` file of a blocked id or version is
refused `install_blocked` too. A plugin that requires a blocked one
keeps running.

**When Hew asks for the list.** The setting is the check-sources switch
the Library uses, shown in Settings > Library and on the Library's Get
plugins card under the one label "Check for new and changed items"
(`app/src/settings/checkSources.ts`).

| When | Request |
|---|---|
| Hew starts | First the cached list's blocks are applied, with no request, and only then do plugins start. Then one request in the background when all hold: the setting is on, at least one installed plugin came from the list, and the cached list is older than six hours |
| Library > Plugins or the Shop Mode Plugins sheet opens | one request when the setting is on and the cached list is older than ten minutes |
| Refresh, or "Check now" with no cached list | one request, whatever the setting |
| Install, Update, or the replacing Install | the package, and nothing else |
| a row's icon comes into use, with the setting on or after Refresh | the icon, once; it is cached under its hash |

After a request that succeeded the blocks are applied again and every
window is told to read its view again (the shell's `plugins-changed`
event; the web store's `hew-plugins` channel). A listener only reads; it
never fetches. Because the background request at start comes after
plugins have started, a newly blocked plugin that starts with Hew can
run for the seconds that request takes, once. With no plugin installed
from the list, Hew makes no request at start, so new blocks arrive only
when Library > Plugins or the sheet is opened or Refresh is pressed.

**A list Hew cannot use changes nothing.** One that is not JSON, has no
`plugins` array, is over 4 MiB, or was written for a newer format is
`plugin_list_invalid` ("Hew could not read the plugin list."), and the
cached list stays in use. When the host cannot be reached Library > Plugins shows
the cached rows with "Could not reach the plugin list. Showing the list
from <time>." A build whose content security policy lets the page reach
no outside host, or whose list address is empty, has the list off:
Library > Plugins says "This copy of Hew does not reach the plugin list. Install
from a file." and file install works as before.

**Updates are marked and announced once.** The count of installed
plugins with an `update` or `replace` offer is kept in `localStorage`
(`hew.plugin.updates`) and shown as a dot on the Library row of the
document window, on the Plugins side of the Library window's switch, and
on Shop Mode's menu button and Plugins row. Settings > Plugins gives the
count in words. The first time a version is seen as
an update, the editor toasts "<name> <version> is available. Update in
Library > Plugins." and Shop Mode toasts the same with "Update in
Settings > Plugins.", which there is the Plugins row of the settings
menu; one toast names at most
three plugins, and `hew.plugin.updates-announced` remembers what was
said.

**The desktop page passes an id and a version, never an address.** The
shell fetches, verifies and stages through five commands in
`plugins/plugin_index.rs`, each checking the calling window:
`plugin_index_view` (the view from the cached list, no request),
`plugin_index_refresh`, `plugin_index_start_check {allowed}`,
`plugin_index_icon {id, fetch}` and `plugin_stage_index {id, version}`.
`allowed` and `fetch` are the values the shell takes on the page's word,
because the setting lives in `localStorage`; without `fetch` only a
cached icon is answered. On the web the page fetches
(`app/src/plugins/pluginIndex.ts`) and the kernel decides, through the
wasm exports `plugin_list_view` and `plugin_list_stage`; a Web Lock,
`hew-plugins-index`, keeps tabs from fetching at once. For tests the
address is replaced by `HEW_PLUGIN_LIST_URL` on the desktop and by the
build-time `VITE_HEW_PLUGIN_LIST_URL` on the web; an empty value turns
the list off.

Nothing on the bus, in `hew-cli` or over MCP installs from the list.
`hew.plugin.list` reports a blocked plugin with the state `blocked`.

### Developer mode and folder plugins

A folder install is for someone writing a plugin, and runs code straight
from a folder, so the desktop offers it only in developer mode. Developer
mode belongs to the shell: it is kept in the file
`plugin-developer-mode` in the app's config folder, read once at start,
and anything in that file but `on` (with or without one line break)
reads as off, so a damaged file turns nothing on. The page's copy is for
display only. Desktop commands:

| Command | Arguments | Returns |
|---|---|---|
| `plugin_dev_mode` | none | `boolean` |
| `plugin_set_dev_mode` | `on` | `boolean`, the value now |
| `plugin_dev_review` | `id` | `{token, consent}` |
| `plugin_dev_request` | none | `{id, path}` (as the request event carries it) or `null` |
| `plugin_dev_request_dismiss` | `id` | nothing |
| `plugin_host_present` | `present` | nothing; the window's plugin host started or stopped |
| `plugin_pick_dir` | `useRequest?: string`, a request's id | the picked folder or `null` |

Turning developer mode on asks in a native dialog: "Turn on developer
mode?", "Hew will run plugin code straight from a folder, where the files
can change at any time. Turn this on only if you are writing a plugin.",
accept "Turn On" (a no is `developer_mode_declined`; `confirmation_open`
while another dialog shows). It is written to its file before it takes
effect. Turning it off asks nothing and takes effect at once: every
folder stops being watched, folder installs waiting for an answer and any
live API request are dropped. Then it is kept: the file is written as
off, or removed if that fails (no file reads as off); if that fails too
it stays off for this run and the answer is `developer_mode_not_saved`,
"Developer mode is off for now, but Hew could not save that, so it may be
on again the next time Hew starts.", which Settings > Plugins shows. Either way
`plugins-changed` is emitted.

With developer mode off, picking a folder, staging one, reading a folder
plugin's file, watching it and reviewing it are all refused
`developer_mode_off`, for a folder installed before as much as a new one.
Such a plugin stays listed and does not run. Packages are not affected.

**The folder.** The canonical path recorded at the pick is the only
root. Every read of a folder plugin's file, the icon included, goes
through one reader (`plugin_host::store::read_jailed`): the root must
still be a folder (`folder_missing` when it is gone or is no longer a
folder), must not be a symbolic link, and must canonicalize to exactly
the recorded path, so no folder above it has become a link either
(`package_path_invalid`). Under it no segment may be a link, the file is
opened once, and what was opened must be a regular file whose canonical
path is inside the root; on Unix it must also be the very file the
checks saw and the one its canonical path names now (device and inode).
A review reads the folder through the same reader.

**Saving reloads; asking for more stops.** While developer mode is on
and the page has listed plugins, the shell polls the folder of every
enabled folder plugin about twice a second, comparing each entry's
path, size and modification time, without following links and stopping
at the package caps (an entry whose name is not valid UTF-8 is
`package_path_invalid`, as in a package); a burst of saves is one change
after about 300 ms of quiet. Then it reads the folder's
`hew-plugin.json` through the reader and compares it with the stored
copy. A field is reviewed when it carries authority or the consent sheet
showed it; every other change refreshes the stored copy:

| What changed | What happens |
|---|---|
| code or other files only | nothing stored changes; `plugins-dev-changed` with `manifest_changed: false` |
| fields that need no review: `version`, `main`, `icon`, `locales`, `description`, `author`, `license`, `homepage`, `source`, `api`, `data`, `agent`; activation events other than a new `on_startup`; commands added (with their class's default permission) or removed; a command's `summary`, `label`, `timeout_ms`, `concurrency`, `params`, `result`, `refusals`; `hew` or `requires` that are met | the stored copy and the record's `version` follow the folder; the grant is kept; `plugins-changed`, then `plugins-dev-changed` with `manifest_changed: false` |
| `permissions` or `optionalPermissions` differ as sets, either way | the record is marked `needs_consent` (`permissions_changed`) |
| `on_startup` newly asked | marked (`startup_added`) |
| `name` or `activationReason` | marked (`consent_text_changed`) |
| a kept command's `class` or `permission`; an added command whose `permission` is not its class's default; `presave` or any other `contributes` kind | marked (`authority_changed`) |
| a command whose name (`<plugin-id>.<command-id>`) another installed plugin declares | marked (`command_name_taken`) |
| the manifest no longer reads | marked (`manifest_unreadable`) |
| it names another id | marked (`id_changed`) |
| its `hew` range or `requires` changed and are not met | marked (`requirements_unmet`) |

When it is marked, `plugins-changed` and then `plugins-dev-changed` with
`manifest_changed: true` and the reason are emitted, and every read of
the folder is refused `dev_consent_pending` until the change is reviewed.
The stored manifest and the grant are not touched, so what the plugin
may do never widens before the person says so. The folder stays
watched: a mark describes a difference, so when the folder's manifest no
longer differs from the stored one in anything reviewed (the typo is
fixed, the permission taken out again) the mark is cleared by itself,
with `plugins-changed` and `plugins-dev-changed` with `manifest_changed:
false`, and the host starts the plugin as before. Nothing else clears a
mark but an accepted review or a fresh install. On `manifest_changed:
false` the host reloads the plugin, and starts it again if it was
running or starts with Hew. `plugins-dev-changed` with a `problem`
(`folder_missing`, `package_path_invalid`, `package_too_large`) says the
folder cannot be watched right now; it is sent once until the folder
lists again, and `plugin_list` carries the same name as `dev_problem` on
the folder plugin's row (`null` when there is none), so a window that
opens later shows it too; the row says `folder_not_checked` while the
plugin is not ready (below).

**Compared when watching starts.** A folder edited while nobody watched
it (Hew closed, developer mode off, the plugin turned off) is compared
the same way when the plugin starts being watched: the first
`plugin_list` after Hew starts (before it answers), developer mode
turned on, the plugin turned on, installed, reinstalled, reviewed or
rolled back. For turning on, installing, a review and a rollback, the
folder's manifest is read before the command writes and compared under
the same hold of the store lock as the write, so the record a host can
read is already marked; otherwise the comparison runs before
`plugins-changed` is sent. The watcher compares again on its first
listing of the folder.

**Nothing is read before a comparison completes.** From the moment a
folder plugin would start being watched until one comparison of its
folder has completed, it is unchecked: every read of its folder is
refused `folder_missing` ("Hew is still checking this plugin's
folder."), so the host holds it as not startable rather than crashed;
`plugin_list` gives it `dev_problem: "folder_not_checked"` (or the
watcher's own problem, if it has one) and `hew.plugin.list` gives it
`state: "checking"`. The set of checked plugins lives in the shell's
memory: it starts empty with Hew, is emptied when developer mode goes
off, loses a plugin that stops being watched, and loses a plugin whose
record a command rewrites (turning it on, an install, a review, a
rollback) until that command's own comparison completes. A comparison
whose read stalls or fails leaves it unchecked, and the watcher tries
again every pass, whether the listing changed or not, until one
completes; then the host is told to try the plugin again. A second
window that lists plugins while the first window's comparison runs, or a
host that reads just after developer mode turns on, gets the refusal,
not the folder. A
rollback of a marked folder plugin brings back the older record and
compares the folder with the older manifest, so it is marked again when
the folder asks for more than that version did.

**Bounded.** Each folder's walk runs on its own short-lived thread and
is waited for about a second; a folder that takes longer (a network
mount that stopped answering) is reported once as `folder_missing` and
not walked again until that walk returns, so it holds up the others for
one interval at most. Walks stop between entries when the watcher is
stopped, and stopping waits for the watcher at most two seconds before
letting it go, so turning developer mode off and quitting are never held
by a folder. A command's own reads of folder manifests are bounded the
same way. Bytes read from a folder while developer mode went off are
dropped (`developer_mode_off`), and a folder stage that read its folder
while it went off is refused and holds no slot.

Event payload: `{id, manifest_changed, reason, problem}`, the last two a
string or `null`.

**Review.** `plugin_dev_review(id)` reads the recorded folder again
(no new pick) and stages it, for a folder plugin with the marker only
(`no_review_pending` otherwise, `folder_id_changed` when the folder now
names another plugin, and any refusal a folder install gets). The
consent payload has `review: true` and lists what was added and what was
removed, and is shown whatever the version. `plugin_commit` then asks
natively, "Allow this plugin's changes?" with accept "Allow"; a yes
replaces the stored manifest and the grant in place (no `previous/`, and
`installed_at_ms`, `enabled`, `data_version` and saved data kept; the
optional grants it still declares kept; starting with Hew allowed again
only by turning it on, if it newly asks to), clears the marker, and emits
`plugins-changed` and `plugins-dev-changed` with `manifest_changed:
false`. A no, a dropped review and one left past ten minutes all leave
the marker; Review can be asked again. A fresh install of the folder
through the ordinary sheet also clears it.

**The live API asks; the person picks.** `hew.plugin.list` (read-only)
answers `{plugins: [{id, name, version, source, enabled, state}],
developer_mode, request_waiting}`: `name` is the cleaned display name, `source` the
source kind, and `state` one of `needs_developer_mode` (a folder plugin
while developer mode is off), `needs_review`, `checking` (an enabled
folder plugin whose folder has not been compared yet), `unreadable`, `blocked`
(the Hew plugin list blocked it) or `installed`; `request_waiting` is whether a live API request still waits. The list is read from the store, so
it names every installed plugin whether or not a window's plugin host has
started. Whether a plugin is running is the page's to know and is
not in it, nor is any path. `hew.plugin.dev {path}` keeps at most one
request, with a random id, for ten minutes. It is refused, recording
nothing:

| Refusal | When |
|---|---|
| `invalid_params` (`-32602`) | no string path, empty, over 4096 bytes, or nothing left once cleaned |
| `developer_mode_off` | developer mode is off |
| `confirmation_open` | a native dialog (a confirmation or a picker) is showing |
| `request_dismissed` | the person dismissed a request less than 60 seconds ago |
| `request_waiting` | a request for another path is waiting |
| `dry_run_host_command` | sent inside a `hew.doc.transact` with `dry_run: true`; checked before every other refusal here |

With no document window open (a connection made while one was), the answer
is the protocol's error `-32002`, "no document attached", not a refusal.
A request is accepted before any window's plugin host has started: the
card that mounts later finds it.

The same path while its request waits answers `awaiting_user` again and
shows nothing new, so a client that asks in a loop cannot bring a
notice back. Otherwise it emits `plugins-dev-request {id, path}` (the
path cleaned and cut to 512 characters) to every window and answers
`{status: "awaiting_user"}`. It never picks, stages, or reads the
folder, and the path is not recorded as picked. `plugins-dev-request`
with `null` tells every window the request is gone: its folder staged,
dismissed, expired, developer mode turned off, or the last host gone (a page
saying its host stopped, or its window closing: the shell drops a closed
window's label itself, and a label whose window is gone never counts).

`plugin_dev_request` answers the waiting `{id, path}` (or `null`) without
taking it. `plugin_pick_dir({useRequest: id})` opens the native folder
picker for request `id` only while it is the one waiting, and only looks
at it; otherwise it is refused `request_gone` and shows nothing. The
request is used up by the folder it led to staging (`plugin_stage_dir`
for a pick made from that request), a Dismiss, expiry, or developer mode
going off. A cancel, or a folder that is refused, leaves it waiting with
the same id and expiry, so the card stays and the person can choose again.
The picker opens at the requested folder itself (the person asked for it
from their own terminal in the ordinary case; the consent sheet and the
native confirmation that follow show the picked folder on its own line),
and only when the path came through cleaning
unchanged, is written plainly (absolute, no `.`, `..` or empty segment),
is not a network place as far as the text tells (on Unix `//`, `/net`,
`/Network`, `/afs`, `/run/user/<n>/gvfs` and `/run/user/<n>/doc`; on
Windows anything but a drive letter on a fixed disk), and is not inside
the plugin store or the app's data or config folders; otherwise it
opens with no start folder. A share mounted elsewhere (`/Volumes/<name>`,
`/mnt/<name>`) cannot be told from the text. What gets staged is what
the person picks. The consent sheet shows that folder's path as data (up
to 512 characters, cut in the middle when longer), the row in Library >
Plugins up to 120, and the native confirmation the cleaned path on its own line under
"Developer folder:" (up to 160, cut in the middle). The picker opens at
the hinted folder only after it is resolved to where it really is (a link into the plugin store or the app's folders is
refused by its target), and with no start folder when it cannot be
resolved. A folder whose path holds a control character, a line break
or a character that changes text direction is refused at the pick
(`folder_path_invalid`). Every value from outside Hew in a native
confirmation (a folder path, a file name, an earlier name, another
plugin's name) is on a line of its own after a fixed label line,
cleaned and cut in the middle, never inside a sentence or quotes. `plugin_dev_request_dismiss({id})`
forgets the request in every window and starts the 60-second quiet. The
pickers (`plugin_pick_dir`, `plugin_pick_package`) count as native
dialogs: while one is open every other dialog command is refused
`confirmation_open`, and they are refused while another is showing. A
folder whose path is not valid UTF-8 is refused at the pick
(`folder_path_invalid`), since its record keeps the path as text. In a
production build neither bus command exists in the shell. A plugin's
realm cannot reach either: its calls go to the kernel of its page over a
connection opened with its grant, which refuses them, and the shell's
router serves only the live API socket.

**The command line asks the same way.** `hew-cli plugin dev <folder>
--live` resolves the
folder to its canonical absolute path (it must exist and be a folder; no
`.` or `..` segments, no trailing slash), sends `hew.plugin.dev` with
that path, and prints the path it sent and "Waiting for you in Hew: choose
the folder and read what the plugin asks for." Every string that came from
the app (names, ids, versions, states, refusal text) is printed with
control and direction-changing characters removed and cut to a bounded
length, so a plugin's name cannot drive the terminal. It then looks at `hew.plugin.list` about once a second and
prints a line when a folder plugin appears or changes after the request:
"<name> <version> is installed from a developer folder and turned on." (installed, turned on, nothing waiting), "Waiting
for you to review a change in Hew (<name> <version>).", "Turn on developer
mode in Hew: Settings > Plugins." or a note that the app cannot read a
plugin's record. A refusal is said in plain words and exits 1 (developer
mode off, a dialog open, another request already waiting, a request the person dismissed a moment ago, plugins not available, or an app older than 1.6 that answers `preview_only`); a refusal
name the CLI does not know is printed as "Hew answered: <name>". The app
closing before it answered the request also exits 1; closing during the
later watching ends the command with 0. `--once`
sends the request, prints the waiting line and exits 0, for scripts.
Ctrl-C ends it. `hew-cli plugin list --live` prints developer mode and one
line per installed plugin.

What it does not do. Nothing completes from the
command line: there is no flag that picks the folder, allows what it asks
for, or turns developer mode on, and the folder it names is only where the
person's picker starts. The list has no folder path and no running state,
so the command cannot know which listed plugin came from the folder it
was given, cannot tell that a plugin is running, and cannot see a reload
that leaves the version unchanged; it reports every folder plugin that is
new or different since it began, and says once that the list does not
show whether a plugin is running. Library > Plugins in Hew shows that.
The MCP server refuses `hew.plugin.dev` to an agent in every build; that
is not a boundary, since a program that can reach the socket can send the
frames itself. The boundary is that the request completes nothing without
the person.

**What the person sees.** In each document window the plugin host shows the request as a small notice in the
bottom right corner, over the model and under any sheet: the line "A
program on this computer asked to load a plugin from this folder:", then
the path on its own in a fixed-width block (cleaned again in the page,
cut in the middle when long, never inside the sentence), with "Choose
Folder…" and "Dismiss". The sentence is ordinary text; the path under it
is labeled "Folder" and cut in the middle past 120 characters. Library >
Plugins shows the same in its own window, including a request that comes
while it is open. It is shown when the event comes,
and also when the window starts (asked with `plugin_dev_request`).
"Choose Folder…" calls `plugin_pick_dir({useRequest: id})`, then the
ordinary staging, consent sheet and native confirmation; whatever the
person does in the picker uses the request up, and every window's notice
goes. A request that came while a pick or sheet was open is shown when
it ends. "Dismiss" calls `plugin_dev_request_dismiss`: the request goes
in every window, and the socket is turned away for a minute. If Hew
could not dismiss it, the card stays and says so. A request that arrives before a window's host has started waits, and the window shows it when the host starts. With no document window open, `hew.plugin.dev` and `hew.plugin.reload` answer `-32002`.

**The switch and the rows.** On the desktop Settings > Plugins has a
"Developer mode" switch, changed with `plugin_set_dev_mode` (a no in the
native dialog is quiet; `confirmation_open` is a plain notice). Settings >
Plugins and Library > Plugins both read it with `plugin_dev_mode`, when
they open and whenever the installer says the store changed; what the
switch shows is what the shell last said. In Library > Plugins,
"Developer folder…" is under Install… only while developer mode is on. A
folder plugin's row reads "Developer folder: <path>" and, below
it, its state: "Needs developer mode" while it is off; "This plugin's
folder now asks for different permissions." with Review and Turn Off
while the record is marked (with a line for `startup_added`,
`manifest_unreadable`, `id_changed` and `requirements_unmet`); and a
`plugins-dev-changed` problem in plain words ("Hew can't find this
plugin's folder." for `folder_missing`), until a later notice for it
carries none. Review stages the review and shows the consent sheet in
review mode; a refusal of the review (`no_review_pending`,
`folder_id_changed`, a manifest refusal) is a plain notice; Cancel
leaves the marker.

**What a row says, and the detail page.** Under its name an enabled
plugin's row says what it is doing: "Running", "Not running yet" (on, and
nothing has started it), or, for a plugin that stopped itself, "Stopped:
<plain reason>. Turn it off and on to start it again." The reason is one
of the host's machine words (`unresponsive`, `timeout`, `violation`,
`error`, `start`), each mapped to a sentence; a word Hew does not know
gets "Stopped." alone, and no reason, no console line and no plugin text is
ever shown inside one of Hew's sentences. On the desktop with several
windows open it reads "Stopped in 1 of 2 windows". The words come from the
shell's `plugin_list` rows (`running_in`, `stopped_in`, `blocked_in`,
`last_stop`, listed again on each `plugins-state` hint) and, on the web,
from the host in the page (`app/src/plugins/hostState.ts`); a folder
plugin's own blocked lines above replace the line. The On/Off switch is
still the person's choice and does not move when a plugin stops.

Selecting a row shows the plugin in the column on the right, with a
"Details" button; Enter on a row does the same as the button. Details
replaces the list and that column with a page: a link back to the view it
came from ("‹ Installed plugins"), the plugin's controls, and three tabs,
reached by keyboard. Escape goes back too.
Overview shows the name, version and source, what the plugin is doing, what
it can do, the optional permissions as switches (required ones are listed,
never switchable) and, in plain words, where its saved data is kept ("stays
on this device, does not travel with a model file, is not part of Undo";
what is saved per model is kept under the model's id, so two copies of one
file share it and a SketchUp file does not bring it back). Console lists
the plugin's lines newest first (`plugin_console_read` and the
`plugins-console` hint on the desktop; the host's last 500 on the web),
each cleaned, cut to 1,000 characters and shown as wrapped text in its own
block, with "Clear view", which only empties what the page shows. Activity
says how many of the plugin's commands have failed, when any have (in this
page on the web; on the desktop summed over the windows open now, read with
`plugin_failures_read`), and
lists the plugin's changes of state newest first in plain words
(`plugin_activity_read`; on the web the changes the page saw while
Library > Plugins was open). This data is read through `app/src/plugins/paneData.ts`.

### Finding out why a plugin stopped

From outside the app (the desktop app running):

```text
hew-cli dispatch hew.plugin.activity '{"id":"com.example.hello"}' --live
hew-cli dispatch hew.plugin.list --live
hew-cli events --live --filter plugin_state
```

- **The kind of stop** is `reason` on the newest `crashed` entry that
  `hew.plugin.activity` returns (newest first): `{"at": ..., "window":
  "main", "state": "crashed", "reason": "violation"}`. The kinds are
  `violation` (the plugin broke a limit of the port: too many messages,
  too much text, a malformed message), `unresponsive` (two pings went
  unanswered), `timeout` (a command did not answer in time), `error`
  (its script threw or its Worker failed), `start` (it could not start),
  `navigated` (its frame loaded another page) and `host` (the host could
  not handle a message). The same word is the
  `detail` of the `plugin_state` event (`{plugin, state: "crashed",
  detail}`), which `hew-cli events` prints as it happens. The `reason:
  "crashed"` a caller sees on a command that was in flight is something
  else: it says the plugin could not finish the call, not why. A command
  that throws, rejects, or returns what cannot be sent answers it and fails
  alone: the plugin keeps running, and the reason is on its console.
  `hew-cli plugin list` and `hew.plugin.list` say whether a plugin is
  installed and turned on, not whether it is running, so use the
  activity list for that.
- **Which limit** a `violation` broke is not in the activity list or the
  event: the plugin's own text never rides in either. It is in Hew's log
  as a `plugins` error line, "Plugin <id> <version> stopped
  (violation): <what>". Turn on Debug Mode (Settings > Advanced) and read
  `diagnostic.log` in the app's log folder, or, in the app, Library >
  Plugins > Details > Activity, which shows the same kind in plain words.
- **The plugin's console** is `hew.plugin.console` on the desktop:
  `hew-cli dispatch hew.plugin.console '{"id":"com.example.hello"}' --live`
  prints its newest lines. In the app it is Library > Plugins > Details >
  Console.

### Where it is kept

Desktop: `plugins/` in the app's data folder (`com.hew3d.Hew`), which
`HEW_PLUGIN_DIR` can move. Web: the same layout under
`plugins/` in the browser's origin-private file system.

```text
plugins/
  <id>/
    hew-plugin.json      the manifest the person consented to, as written
    installed.json       the record
    storage.json         the plugin's saved data
    files/...            the package's files (none for a folder install)
    previous/            the version before, with the same layout
  .staging/<id>-<token>/ an install being written
  .index/                the cached Hew plugin list
    plugin-list.json     the list as fetched
    state.json           when it was fetched (`fetchedAt`, milliseconds)
    icons/<sha256>.png   icons, each named by its hash
```

`.index` is not a valid plugin id, so no plugin's folder can take its
place.

An install is written whole into `.staging/` and moved into place; a
failure part way leaves a staging entry, which listing ignores and the
next install of the same id clears. Every path the store builds comes
from a validated id and a validated package path, so nothing it reads or
writes is outside `plugins/<id>/` (or, for a folder install, the folder).

`storage.json` is one JSON object of string keys (1 to 256 bytes) to
string values (the runtime's JSON text), at most 5 MiB as written; a
write past that is refused `storage_quota` and writes nothing. It belongs
to the plugin, not one version of it: an update and a rollback carry the
current copy to the version that takes over, and uninstalling removes
it. Only an installed plugin has one, and a key is only ever a key in
that object, never part of a path. On the desktop the four commands
`plugin_storage_get`, `plugin_storage_set`, `plugin_storage_delete` and
`plugin_storage_list` read and write it, each write through a temporary
file and a rename, and a change is announced to every window with the
event `plugins-storage-changed` (`{id, keys}`, no `scope`).

### Plugin data

Everything else a plugin keeps lives beside the store, not in it:
`plugin-data/` next to `plugins/` (in the app's data folder on the
desktop; with `HEW_PLUGIN_DIR` set to a folder of another name, beside it
as `<name>.plugin-data`; at the top of the origin-private file system on
the web).

```text
plugin-data/
  <id>/
    documents/<document-id>.json   per-document storage
    console.log, console.log.1     the plugin's console (desktop)
    activity.json                  what the windows reported (desktop)
    usage.json                     the running total for the quota
```

No install, update, rollback or developer-folder path looks at this
tree, so no version swap can lose or carry it. Uninstalling removes it
first, before the plugin's record, so an uninstall cut short leaves the
plugin installed (and removable again), never data kept for a plugin
that is gone; the web store's recovery of an interrupted change restores
only `plugins/`, never this tree. A different package installed later
under the same id starts with nothing. Every write is refused
`not_installed` for an id with no record, so nothing is ever made for a
plugin that is not there; the plugin id and any document id are checked
before a path is built from them. On the desktop a link, or anything
that is not a regular file or folder, where the tree expects one is
refused `storage_unreadable` and is never followed or rewritten.

**The sweep at store open.** A store removes data left behind by a
plugin that is no longer installed. By its first listing at the latest it
deletes `plugin-data/<id>/` for every id that has no folder in `plugins/`,
and on the web that id's `hew.plugin.<id>/` keys, and logs each removal.
A folder in `plugins/` whose name is a plugin id protects that id's data,
even when its record is missing or cannot be understood. The sweep
touches only a real folder or a key that names a plugin id, and follows
no link.

The sweep runs under the store lock; on the web it needs Web Locks and
waits for the recovery of an interrupted change. It removes nothing when
`plugins/` is absent, when anything it looks at cannot be read, or while
an interrupted swap has left an installed version only in `.staging/`. A
sweep that a failed read stopped runs again at the next listing. The
desktop shell's sweep does not reach the page's localStorage.

**One quota.** Everything under `plugin-data/<id>/` counts toward 50 MiB
per plugin, each file at least 4 KiB; past it a write that would grow the
tree is refused `storage_quota` and writes nothing, while one that does
not grow it never is. The total is kept in `usage.json` rather than
measured on every write: it is raised before a write to cover both the
old and the new copy and lowered after, so an interruption leaves it too
high, never too low. A missing or damaged total is measured again by
walking the tree (names and sizes only), and a total that refuses a
write is measured again before the refusal stands, so one left too high
corrects itself.

**Per-document storage.** One JSON object of string keys to string
values per (plugin, document), `documents/<document-id>.json`, at most 5
MiB as written, with the same key rules as plugin storage (1 to 256
UTF-8 bytes, well-formed text). The document is named by the `.hew`
manifest's `document_id` ("The document id" above), checked as exactly
the 36-character lowercase UUID form (`document_id_invalid` otherwise).
Deleting the last key removes the file. On the desktop the commands are
`plugin_doc_storage_get`, `plugin_doc_storage_set`,
`plugin_doc_storage_delete` and `plugin_doc_storage_list`, taking `{id,
docId, key?, value?}` with the refusals of the plugin-storage commands
plus `document_id_invalid` right after the plugin id; a change is
announced with `plugins-storage-changed` as `{id, scope: "document",
document_id, keys}`. The web store has the same four calls and posts the
same fields on its channel.

What per-document storage is not, plainly:

- It stays on this device. It does not travel with the file: a copy of
  the `.hew` sent to someone else arrives without it.
- It is not part of Undo. Undoing a change in the model leaves the data
  as the plugin last wrote it.
- A `.skp` file has no place for the document id, so data kept for a
  document opened from a `.skp` does not survive closing and reopening
  it.
- Two copies of one `.hew` (a file duplicated in the Finder, say) carry
  the same document id, so they share the data.

**What the windows report.** Each window's plugin host tells the desktop
shell what a plugin is doing there with `plugin_report_state {id, state,
reason?, seq}`. The window is the one the shell saw call, never one the
page names. `seq` grows with every report a page sends (the clock in
milliseconds, or one more than the last report's when the clock is not
past it), so it also grows across a reload of the page; two reports can
reach the shell out of order, and the shell ignores one older than the
one it holds for that window. `state` is one of `enabled`, `activating`, `activated`, `crashed`,
`blocked`, `idle` or `unloaded` (`invalid_state` otherwise); `reason` is
cleaned and cut to 160 characters. One window may report about one
plugin 30 times in 10 seconds (`report_too_often` past that). A report
that changes the window's latest state or reason is kept in memory,
announced with the event `plugins-state` (`{id}`, a hint to list again),
and added to `activity.json`, which keeps the last 500 entries (`{at,
window, state, reason}`) and is written at most once a second per
plugin, in batches, by the shell alone. A window that closes takes its
reports with it. `plugin_list` rows carry the sum over open windows:
`running_in` (activating or activated), `stopped_in` (crashed),
`blocked_in`, `idle_in` (unloaded for sitting idle; it starts again when
needed), and `last_stop` (`{reason, at}` of the newest crash still
reported, or `null`), so Library > Plugins can show a crashed plugin as stopped.
`plugin_activity_read {id}` answers the entries, newest first. On the
web Library > Plugins reads the host's state directly.

**Failed commands.** A host counts, in memory, the commands each plugin has
answered as failed (an uncaught error, a result that cannot be sent or is
too large); a refusal, a timeout and a stop are not counted, and no count
stops a plugin. On the desktop it sends the count with
`plugin_report_failures {id, count}`, at most once a second per plugin. The
shell keeps the last count of each window until the window closes or its
page starts again, tells every window `plugins-state` when one changes, and
`plugin_failures_read {id}` answers their sum.

**Console.** Each window's host sends a plugin's console lines to the
shell about once a second with `plugin_console_append {id, lines:
[{level, text, at}]}`: at most 64 lines a call (`too_many_lines`),
levels `log`, `info`, `warn` or `error` (`invalid_level`), each text
cleaned and cut to 2,000 characters again by the shell, each time
clamped to the shell's clock. One plugin may write about 256 KiB a
minute across windows, each line counted as the log stores it (its JSON
and the newline); lines past that are refused, not queued (the
answer `{accepted, dropped}` counts them; a call none of whose lines fits
is refused `console_rate_limited`). The shell alone writes
`console.log`, one JSON line each, and renames it to `console.log.1`
once it would pass 1 MiB, replacing the one before. The event
`plugins-console` (`{id}`) says there is more to read; it carries no
line. `plugin_console_read {id, limit?}` answers the newest lines,
newest first (200 by default, at most 1,000). On the web the console
stays in memory only. Apart from that cleaning and the cut to 2,000
characters, a line is stored and returned as the plugin wrote it: Hew
removes no path, name or other personal text from it.

**The live API.** `hew.plugin.activity {id}` (read-only) answers
`{entries}`, as `plugin_activity_read` does; refused `invalid_params`,
`not_installed`, `plugins_disabled`, `no_plugin_dir`.
`hew.plugin.console {id, limit?}` (read-only) answers `{lines: [{at,
level, text}]}`, newest first, from the same stored console: 200 lines by
default, 500 at most, and a `limit` outside 1 to 500 is refused
`invalid_params`. The desktop shell answers both; on the web each is
refused `host_capability_missing`. Neither is offered to an agent through
MCP, and both are refused inside a rehearsal.
`hew.plugin.reload {id}` asks every window to reload a developer-folder
plugin, through the same `plugins-dev-changed` event (with
`manifest_changed: false`) a change in its folder sends, and answers
`{status: "reloading"}`. It is refused, changing nothing, unless the
plugin was installed from a folder (`not_a_developer_folder`), developer
mode is on (`developer_mode_off`) and it is installed (`not_installed`).
With no document window open it answers the protocol's error `-32002`
instead. It is refused for a
plugin a window reports crashed (`plugin_stopped`), or blocked or waiting
for a review (`plugin_blocked`), and for one the person has turned off
(`plugin_turned_off`): a plugin that stopped stays stopped until a person
turns it off and on, and a reload is not a way around that or around a
review. At most one reload per plugin every 2 seconds
(`reload_too_soon`). Inside a rehearsal (`dry_run`) it is refused
`dry_run_host_command` before any of these, as every `hew.plugin.*`
command is, the two that only read included. Nothing else about plugins is reachable from the
socket.

`installed.json`:

| Field | Meaning |
|---|---|
| `schema` | record format, first in the file; `1` |
| `id`, `version` | the plugin and the installed version |
| `source` | `{"kind":"file","name"}`, `{"kind":"dir","path"}`, or for an install from the Hew plugin list `{"kind":"index","id","url"}`, where `url` is the source's canonical reference |
| `installed_at_ms` | when it was installed |
| `grant` | the permissions the person accepted (the manifest's `permissions`) |
| `optional_granted` | optional permissions granted later |
| `enabled` | on or off; a fresh install is on |
| `startup_allowed` | false at install; set by the first time the person turns the plugin on by hand, so a package cannot start itself just by being installed |
| `data_version` | the plugin's data format; an update keeps the installed value |
| `signer` | null until signing exists |
| `needs_consent` | present and `true` while a folder plugin's manifest change waits for review; anything there but `false` counts as set |
| `needs_consent_reason` | why: `permissions_changed`, `startup_added`, `manifest_unreadable`, `id_changed`, `requirements_unmet`, `consent_text_changed`, `authority_changed` or `command_name_taken` |

Three more are written with the Hew plugin list: `blocked` (`{reason,
link?, version?}`, present while the list blocks the plugin; any value
there counts as blocked), `package_sha256` (the hash of the package a
file or list install came from) and `index_commit` (the commit a git
source was read at). An update or a rollback never carries any of the
three over from the record it replaces, and nothing reads the last two
yet.

These five ride as unknown fields, so they need no new record format.
Fields Hew does not know are kept and written back. A record with a
higher `schema`, or one that does not read, is listed as unreadable with
only a removal offered, and is never rewritten.

A plugin whose record reads but whose stored manifest this Hew refuses
(a rule became stricter, say) is not loaded. It is listed as unreadable,
with the manifest error's explanation, and `hew.plugin.list` answers
`unreadable`. Installing a package that parses over it is an update: it
keeps what an update keeps, and the saved data. For a folder plugin that
means choosing the folder again.

### Updating, rolling back, turning off, removing

Installing a package over an installed id is an update. The installed
copy moves to `previous/` (the copy before that is dropped), the new
record keeps `enabled`, `data_version`, unknown fields, and the optional
grants the new manifest still declares, and the sheet shows what is new
since the accepted grant. "Roll back to <version>" appears when the
version in `previous/` is earlier than the installed one (semver
precedence), and swaps the two. Only one other version is kept, so
after a rollback, or after an older version is installed over a plugin,
what `previous/` holds is newer and there is no Roll back. The row then
carries `kept_newer_version`, and the card shows "Update to <version>"
for the kept copy unless the plugin list already gives the card an
Update or Install button, which wins. Pressing it asks first, worded as
an update ("Update this plugin?" on the desktop), with everything that
version will be able to do, and makes the same swap by the same call as
Roll back; the desktop shell words its dialog by comparing the two
records, never from what the page says. The same version installed again
fills neither field. A folder row over a newer kept package has the
button, and its dialog says the folder is left as it is. A package row
over a newer kept folder record has it only while developer mode is on,
and its dialog names the folder. The plugin list's update mark and
update notice do not count a kept copy. Both buttons are disabled, with
"The Hew plugin list blocked version <v>.", while the list blocks the
version in `previous/`. The version coming
back follows the install rules, checked
against what is installed now before anything moves (on the desktop
before the person is asked): its `hew` range (`hew_version_unsupported`),
what it requires (`dependency_missing`, `dependency_cycle`), and no
command name another installed plugin has (`command_name_taken`). Turning a plugin off also turns off every enabled plugin that
requires it, and Library > Plugins names them. A plugin whose required
plugin is missing, off or at a version outside the range it asks for
cannot be turned on: its switch is disabled and names what it needs. Uninstall
asks first, names every enabled plugin that requires the one being removed,
directly or through another, turns those off, and removes
`plugin-data/<id>/` first, then the folder (its saved data included), any
staging entry, and the plugin's `hew.plugin.<id>/` settings keys.

**An update while the plugin's commands run.** Replacing an installed
package (an update, a reinstall, a roll back) does not fail a call that
meets it. A call that has not yet been handed to the old version is
served by the new one, if the new manifest declares the command with the
same class and the call's params pass the new schema; otherwise it is
answered `plugin_unavailable`. A call already running in the old version
finishes there before the old version is stopped, within its own
timeout, and the calls its handler makes stay with the old version. No
call runs twice. The exceptions and limits:

- A developer-folder reload and `hew.plugin.reload` do not wait: a
  running call ends `plugin_unavailable`, as the developer asked.
- An update that takes a permission back does not wait either. The old
  version stops at once.
- If a running call outlives its timeout, the old version is stopped as
  for a reload, not as a crash. A command the person clicked shows
  "<name> was updated before this finished. Try it again."
- A mutating call from the socket (`hew-cli`, MCP, another app) takes
  the document before the host sees it. If the old version's running
  command is read-only and then needs the document, the two wait on each
  other until the old command's timeout ends it. The socket call is then
  served by the new version. The busy notice shows meanwhile, with
  Cancel. A call that arrives through the app does not have this limit:
  it waits for the old version holding nothing.
- While the old version finishes, a file it reads from its package is
  the new package's file. A call that breaks on it fails as any failed
  call does.

On the desktop each of these that widens what a plugin may do, or
removes it, is confirmed in a native dialog the shell builds from what
it holds: installing, widening a grant, rolling back, turning a plugin
on, and uninstalling. Turning one off and narrowing a grant ask nothing.
A plugin chooses its own name, so every one of these confirmations also
shows its id: an "ID:" line after the name in a native dialog, small type
in the web sheets.
Only one such dialog shows at a time; another command that needs one is
refused `confirmation_open` meanwhile. A no is `enable_declined`,
`uninstall_declined` or `rollback_declined` (an install answers `null`,
a grant change the record unchanged). When the record (or, for a rollback, the previous version) is no longer
the one the person was shown, because another window changed it
meanwhile, the question is asked again with the current facts. The
desktop shell raises `plugin_changed` nowhere; the web store raises it,
and the page reads the row again and asks again. A second action while
a native confirmation is open is refused `confirmation_open`, and the
open question's window comes to the front. A
desktop build whose content security policy lacks the realm boot
script's hash (the Tauri CLI run directly instead of through
`shells/tauri`'s scripts) refuses every plugin command
`plugins_disabled`, since no realm could start; Library > Plugins shows "This
build of Hew was not given the policy plugins need, so plugins are
turned off." as an error, and the shell logs how to build it properly.
In that dialog Cancel is the
default button: Enter on a fresh dialog, Escape, and closing it all
answer no (on every desktop; macOS uses an `NSAlert` in which Return and Escape answer no).

### What the consent sheet shows

The sheet appears before anything is written, on every tier, from the
payload `plugin-host` builds (`consent`); on the desktop the shell then
shows a native confirmation built from the same payload it holds, so what
is confirmed is what Rust holds, not what the page sent. The sheet shows,
in order:

- the plugin's name and version, its id in small type, and where it came
  from ("From file", "From the Hew plugin list. Published at <source
  reference>.", or
  the folder path with a line that its files can change after install).
  A name or reason written as a catalog key shows the message from the
  package's `en` catalog, else from its default catalog, whatever
  language Hew is in ("Languages"); a key in neither shows the plugin's
  id for the name;
- "Unsigned. Hew cannot tell who made this." for every package that did
  not come from the Hew plugin list, until signing exists. For one from
  the list, while the check-sources setting is on, the sheet says "Hew
  checks the plugin list when it starts. You can turn that off in
  Settings > Library.";
- for an update, "Replaces <name> v<version>. Hew cannot check it is the
  same author."; for the installed version again, "Replaces the installed
  copy of v<version>." under the title "Install this plugin again?";
- Hew's warning, in a highlighted box, for a manifest that declares a
  window, whatever its permissions (`window_can_send` in
  `crates/plugin-host/src/consent.rs`): "This plugin opens a window. A
  plugin's window may be able to send what the plugin reads to the
  internet without asking you. Go ahead only if you trust who made it."
  On Chromium in the web app the second sentence is "In this browser,
  a plugin's window can send what the plugin reads to the internet
  without asking you." The plugin's cards and page keep one line of
  it. Which form shows is decided in `app/src/plugins/windowWarning.ts`:
  the firm one on Chromium web; none on Firefox web, in Shop Mode, and
  in the Linux app once the shell has answered that link preconnect is
  off; the soft one everywhere else, which is the other web engines,
  the macOS and Windows apps, and the Linux app on WebKitGTK older than
  2.42 or before the shell has answered. The desktop's native
  confirmation carries the warning under the same rule. A folder
  review warns only when the change brings the plugin's first window;
- the permission lines, then those the plugin "May ask for later";
- for an update, "New since <version>" with the added lines highlighted,
  and "No longer asks for" with the removed ones (`update.removed`,
  `update.removed_optional`);
- for a review of a folder plugin's change (`review: true`), "This
  plugin's folder now asks for different permissions." in place of the
  replacement line;
- "The plugin says", a separate block holding the plugin's own
  `activationReason` as plain text.

The plugin's name, reason, and file name pass through one cleaning
function before they reach the payload (control, bidirectional, and
zero-width characters removed, whitespace collapsed, length capped), and
the app never renders package text as markup. An icon is shown only as an
`<img>` with a blob URL. Escape cancels, Enter does nothing, and focus
starts on Cancel.

The permission lines, exactly:

| Permission | Line |
|---|---|
| `model.read` | Read the model: every object, component, material, tag, and attribute |
| `model.write` | Change the model: draw, move, delete, and edit geometry |
| `attributes.write` | Store its own data on parts, materials, and the document |
| `attributes.write:<ns>` | Store data under the "<ns>" namespace |
| `view` | Change the selection, hide and show parts, and move the camera |
| `documents.save` | Save, export, and import files |
| `documents.discard` | Close or revert documents |
| `documents.other` | Act on every open document, not only the current one |
| `files` | Ask you to pick files, and save files you choose |
| `clipboard` | Read and write the clipboard |
| `library` | Add to and change your Library |

The page's words are in `app/src/plugins/permissionCopy.ts`. Rust
reports each line to the page as a code and its arguments, and
`app/src/plugins/messageCoverage.test.ts` fails on a code that has no
message. The native confirmations take their words from the per-locale
dialog files (`docs/LOCALIZATION.md`, "Plugin text"), and
`crates/plugin-host/src/consent.rs` keeps the English lines.

## How a plugin runs

Started in every build, by `App.tsx` through `app/src/plugins/loaderRoots.ts`
(`loadPluginHost`). Each document window has its own host
(`app/src/plugins/host.ts`, `hostCore.ts`). Shop Mode has one too, with
`platform: 'shop'` (below); it has no plugin management.

**Shop Mode.** `ShopApp` starts the host through the same loader root
(`useShopPluginHost` in `app/src/shop/usePluginHost.ts`) once its Scene
exists; Shop names no
plugin module and has no words of its own about plugins. Its bridge is
small: the Scene, the viewport, `reconcile` (the renderer's hidden set
pushed again), `reseedViewState` and `reconcileVisibility` (the hidden
nodes and tags read again from the document's registries and pushed, as an
open does). It has no selection, isolate, entering or Scenes target, so
those view directives do nothing there. Plugins get at most `model.read`
and `view` (the kernel narrows the grant). Shop loads each document into the
same Scene in place and never pumped the Scene's events, so the hook notes
`document_opened` after every open and `document_closed` when the page goes
away, and pumps; with no host running it makes no kernel call. Shop's
harness is `window.__hew_shop_test`, and the host attaches its `plugins`
test hooks there.

**Registration and start.** For every enabled plugin the host registers
the commands of the manifest the store holds (never a folder's live
copy). A plugin starts the first time one of its commands is called, or
with Hew when its manifest declares `on_startup` and the user turned it
on by hand at least once (`startup_allowed`), or with the first event
its manifest lists (below). On start the host opens
the plugin's own bus connection with the grant the kernel builds from
the stored record (`plugin_grant_json` from `grant` and
`optional_granted`), sends `hew.meta.hello` and `hew.doc.attach` on it,
and creates the realm. `hello.activation` says why: `command`,
`startup` or `event`. A realm lives until the plugin is turned off,
crashes, changes (an update, or a grant other than an optional
permission added: see "Optional permissions"), sits idle, or the window
closes.

**Idle.** A realm that has no command open, nothing queued either way,
no storage, file or permission request open, and has exchanged no
message with the host (pings and their answers aside) for 10 minutes is
unloaded: `unload` with reason `idle`. Every message counts, events
delivered to it included, so a plugin that answered its command and
keeps reporting, logging or calling stays; one silent for 10 minutes
does not. For up to 2 seconds after `unload` the host still takes the
realm's storage writes and its `unloaded`, and drops anything else it
sends then (not a reason to stop it); the SDK runs the
`hew.lifecycle.on('unload', fn)` handlers with the reason, waits for a
promise one returns and for the storage writes they made (at most
1.5 seconds), then says `unloaded`. Then the realm is stopped as on any
unload: pending writes land, the connection closes and its event
subscriptions go with it, `plugin_state` `unloaded` (detail `idle`) is
reported, and the plugin is `enabled` again with its commands still
registered. Storage writes that reached the host before the stop are
made before it, not dropped, even those it had not handled yet: when the
realm says `unloaded`, that is every write it sent before (messages
arrive in order). When the 2 seconds run out first, a write still on its
way to the host then is lost with the realm. The SDK's
1.5 seconds are inside the host's 2 on purpose: a realm that keeps to
its limit is heard out. The next call to one of them starts it again; a
call that comes during those 2 seconds waits for them and then starts it
(one start for every call that waited). An event the plugin listens for
that fires during those 2 seconds, or after the realm is gone and
before its listener is subscribed again, can be missed: the leaving
realm may get it but can no longer act on it, and nothing else is
listening yet. A plugin that starts with Hew is never unloaded for
idleness.

**Starting on an event.** For an enabled plugin that is not running,
not stopped and not blocked, whose stored manifest has `on_event` and
at least one name in `contributes.events`, the host keeps a listener: a
connection of the plugin's own, with the grant from the stored record,
that says hello, attaches and subscribes to those names. A name the
grant cannot receive is denied and not listened for (no listener at all
when none is left). The first event starts the plugin (`activation`
`event`). The handover is one step: when the starting plugin's
connection has said hello and attached, the host subscribes it to the
listener's names and closes the listener before any event is drained
again, so every event drained before went to the listener and every one
after comes on the plugin's connection. Both kinds are held while the
plugin starts, at most 64 (the oldest go first; how many were dropped is
logged once), and handed to the realm, in the order they came, right
after it says hello: none is lost and none arrives twice. A command
that starts the plugin does the same handover. At least 10 seconds pass
between two starts of one plugin by an event (events that come sooner
wait, held, and start it when the time is up); after a start that
failed the wait doubles, up to 5 minutes, and a start that works brings
it back to 10 seconds. The listener closes when the plugin starts, is
turned off, stops, is blocked or removed, and when the window closes;
it opens again when the plugin is idle-unloaded or a start fails
without stopping it. Events it held for a start that then never comes
(the plugin blocked, turned off or stopped while it waited out the 10
seconds) are dropped with it, never handed to a later start. A grant
widened while the listener is still opening applies once it is open: it
takes the wider grant and subscribes to the names the old one refused.
On the desktop, while the document has no id yet, the host waits for
one with a single wait per plugin, which a stop ends. On Shop the
listener's grant is the viewer one.

**The realm.** A sandboxed `srcdoc` frame (`allow-scripts` only, so an
opaque origin) whose one inline script is the boot script
`app/src/plugins/boot/boot-1.js`, pinned by hash in both the page's
preview policy and the frame's own. The boot script answers a nonce
handshake, takes a control port, and starts one classic Worker from a
`blob:` whose text is the SDK runtime followed by the plugin's `main`,
then hands the Worker the realm port. `main` is therefore one classic
script, run in strict mode after the runtime: bundle to a plain script
or an IIFE; `import` and `export` at the top level are not allowed. The
page's policy has no `blob:` in `script-src`, so inside the Worker
`importScripts` and `import()` of a blob are refused; nested Workers
from `blob:` work (see "The Worker's scope" below). The realm has no
network: its own policy says `connect-src 'none'`. A `srcdoc` frame also
inherits the page's policy, and a request must pass both, so the
`https:` that the web page's `connect-src` allows for Library sources
never reaches the realm; the page's policy can only narrow what the
frame may do. The realm also has no storage of the page's origin, no DOM
of Hew's, and no way to call the desktop shell.

**The Worker's scope.** Before `main` runs, the runtime removes from the
Worker's global scope (from the global, every object on its prototype
chain, and `navigator` and its chain, each hole filled with a fixed
`undefined`) every API a plugin has no sanctioned use for that is storage
of its own, a channel, or ambient authority: `caches` and the
CacheStorage interfaces, `indexedDB` and the IDB interfaces, the file
system entry points, `navigator.storage`, `navigator.locks`,
`navigator.serviceWorker` and the service worker interfaces,
`BroadcastChannel`, `SharedWorker`, `fetch`, `XMLHttpRequest`,
`WebSocket`, `EventSource`, `WebTransport`, `importScripts`,
`navigator.sendBeacon`, `FontFace` and `fonts`, `Notification` and push,
background sync and fetch, and `cookieStore`. What stays is what a
plugin needs: `Worker`, `Blob`, blob URLs, `WebAssembly`, message
channels, `crypto`, timers, text coding, `structuredClone`,
`performance`, typed arrays, canvases and image bitmaps for computation,
and the console. `Worker` is replaced: a nested Worker can be started
only from a `blob:` URL the plugin made in that scope, only as a classic
Worker (`type: 'module'` is refused), and runs the same lockdown before
the plugin's own code, at every depth. A Worker from a `data:` or any
other URL is refused `SecurityError`. This is defense in depth, not a
boundary Hew relies on: the frame's policy and the host's checks on the
port are. It matters most on WebKit (the Linux and macOS desktop), where
a Worker of an opaque-origin frame has a working CacheStorage that
every plugin shares, kept on disk under the app's data folder, outside
the plugin's 5 MiB, and kept after an uninstall; in Chromium `caches`
is absent there anyway. The residual: a plugin that found a way around
the lockdown could keep data in that shared cache, which Hew cannot see
or delete, and read what another plugin put there. On WebKit
`navigator.locks` refused an opaque origin (`SecurityError`) and a
`BroadcastChannel` reached no other realm even before the lockdown, and
the realm frame can create a nested `about:blank` frame despite
`frame-src 'none'`, in which nothing runs.

**Building a compiled module for the realm.** The frame's own policy
(`REALM_CSP` in `app/src/plugins/realm/frame.ts`) is `script-src blob:
'sha256-...' 'wasm-unsafe-eval'`: WebAssembly may compile, but there is no
`'unsafe-eval'`, so `eval` and the `Function` constructor throw
`EvalError` in the Worker. Emscripten's embind builds its call wrappers
with the `Function` constructor, so a module that uses embind must be
built with `-sDYNAMIC_EXECUTION=0`, which makes it use wrappers that need
no code generation. The Worker is a classic one (the boot script calls
`new Worker(url)` with no `type`, and a `type: 'module'` nested Worker is
refused), so the plugin's script and every Worker it starts are classic
scripts. Emscripten's ES6-module output (`-sEXPORT_ES6`) has a top-level
`export default` and reads `import.meta.url`, both syntax errors in a
classic script: build it without them (drop the `export default` and the
`import.meta.url` use, or leave `EXPORT_ES6` off and use the default
output).
Do not take `navigator.hardwareConcurrency` for the core count: a
browser engine may cap it (WebKit reports at most 8).

**The port.** `sdk/plugin/src/protocol.ts` lists every message. Every
field whose size a plugin chooses is text (params, results and stored
values cross as JSON text), so the host measures a message by adding
lengths. The host checks every message (`realm/validate.ts`): a known
type, exactly its fields, each of the right type and size, at most
1 MiB of text per message, at most 1,000 messages and 16 Mi characters
in any rolling second, and forward and request ids that the host itself
issued and that are still open. Anything else stops the plugin.
What counts is every message the Worker posts to the host, of any type:
bus calls, storage and file requests, console lines, progress, replies to
a forward, pongs. The 1,000 a second is counted over all of them
together, one each however large (the characters limit counts the text).
One bus call is one message, and a `hew.doc.transact` is one bus call
whatever it holds: a transaction of 500 commands is one message and one
pending call. A plugin with many reads to make should batch them in one
dry-run `hew.doc.transact` with `expect_generation` (HEW_API.md §6.5 and
§6.6), which also tells it if the model moved. The 1,000 pending calls
are the bus calls the host has accepted from a plugin and not yet
answered (queued behind the host's slices, or dispatched and waiting for
the document or a nested command); one more stops it.
Messages are checked and counted when they arrive, then handled in
arrival order a slice at a time (about 8 ms of the page's time, then the
page runs before the next slice), so a burst of costly calls cannot hold
Hew. A plugin may have at most 1,000 bus calls waiting in the host;
more stops it.

The SDK keeps a plugin that uses it as documented inside every one of
these limits: it cuts console arguments (16 of 2,000 characters each,
50 calls a second; calls past that reach neither the log nor the
Worker's own console; the host then keeps fewer, below), error messages and stacks, progress labels and
refusal explanations to size; it refuses a bus request over 1,000,000
characters (`RangeError`), a storage key over 256 UTF-8 bytes
(`storage_key_invalid`), a stored value whose JSON is over 1,000,000
characters (`storage_value_too_large`) and a package path over 1,024
characters (`file_missing`) without sending them; and it keeps at most
32 storage requests and 8 file requests open, holding the rest until
answers come. Bus calls are not held back: a plugin that sends more than
1,000 in a second is stopped.

**Console.** What a plugin writes to its console reaches Hew's log (the
level kept, the line prefixed with the plugin's id) within the host's
own budget, which is tighter than the SDK's 50 a second: at most 20
lines a second, and at most 200 lines in one run of sustained output.
Past 200 the log says once that further output is not shown, and
nothing more from that plugin is logged until it has been quiet for
10 seconds. Lines over these budgets are dropped, not a reason to stop
the plugin.

**Limits.** A command must answer within its declared `timeout_ms`,
clamped to 1 to 50 seconds (50 when it declares none; the same ceiling
as "Compounds"), counted from the moment its plugin is handed the call. Starting
a plugin has limits of its own: on the desktop the host waits for the
window's document id (it never guesses one), and for the document to let
the plugin's connection say hello, together at most 10 seconds, and a
plugin that does not start for one of those reasons is not stopped: the
call is answered `unavailable` and the next one tries again. The frame
then has 5 seconds to answer, and `main` 10 seconds to finish its
top-level code. A plugin's Worker must answer the host within a few seconds,
always, not only while it serves a command: the host pings it every
2 seconds from the moment it has said hello, and a realm that misses two
pings in a row (silent for roughly 4 to 6 seconds) is stopped. The
runtime answers a ping only between tasks, so a handler (or a timer, or
anything else) that computes without yielding for more than about
4 seconds is stopped. Yield to the event loop at least every 2 seconds:
`await new Promise((r) => setTimeout(r, 0))` (awaiting an already
resolved promise is not enough; it does not let the ping through), or
move heavy work to a nested Worker, which has its own thread and does
not block the realm's. Before hello, while `main` itself runs, there are
no pings: the plugin has 10 seconds to finish its top-level code.

There is no memory cap. The realm shares the browser tab's process, and
the web platform offers no limit per Worker. A plugin that allocates in
the JavaScript heap is stopped by the missed pings, and its Worker ends
about 2 seconds after that; a plugin that allocates very fast can still
exhaust the memory the page shares and take the browser tab (or the
desktop window) down first. Memory held in buffers outside the
JavaScript heap (`ArrayBuffer`s) is not stopped at all: a plugin that
keeps gigabytes of them while answering its pings keeps running.
Stopping a plugin (a crash) removes the frame, which ends
the Worker, closes its connection, unregisters its commands, answers
every open call `failed: crashed`, reports `plugin_state` `crashed`,
logs an error line, and shows a notice. The `plugin_state` detail is the
kind of stop as one word (such as `error`, `unresponsive` or
`violation`), the same word the shell's report carries:
every subscriber gets that event, other plugins and socket clients
included, so what the plugin wrote never rides along. Its own text goes
to its console and the log only. It stays stopped in that window until
it is turned off and on again (or, for a folder plugin, its folder
changes: see "Reloading" below). The notice says so: "<name> stopped
working. To start it again, turn it off and on in Library > Plugins."
Shop Mode has no Library > Plugins, so there it says "<name> stopped
working. Reload the page to start it again.": a reload starts a new host,
where the plugin is no longer stopped. A change to its permissions does
not end the stop: the plugin takes the new grant and stays stopped, with
its commands unregistered. Installing a new version of it does end it.

**Not startable.** A plugin that the store says may not run now is
`blocked`, never stopped: no crash record, no notice, no `crashed`
state. Its commands stay registered, so a caller is answered
`unavailable` (`plugin_unavailable`) rather than told the command does
not exist; a realm it had is stopped as when it is turned off (`unload`
`disable`, its open calls answered `unavailable`). The reasons, which
`__hew_test.plugins.reasons()` reports beside `states()`:

| Reason | When | Lifted by |
|---|---|---|
| `blocked` | a record that carries `blocked`, written from the Hew plugin list; checked before every other reason | the next sync after the list drops the block, or after a version the block does not name is installed |
| `needs_developer_mode` | a folder plugin while developer mode is off (the host asks the shell, `plugin_dev_mode`, at every sync; off when it cannot say), or a read refused `developer_mode_off` | the store saying otherwise at the next sync (developer mode turned on) |
| `needs_review` | a record whose `needs_consent` is anything but absent or `false`, or a read refused `dev_consent_pending` | the next sync after the marker is cleared (a review accepted) |
| `folder_missing` | a folder plugin's start whose read of `main` is refused `folder_missing` | the next start: a call to one of its commands, or a reload |
| `main_missing` | a folder plugin's start whose read of `main` is refused `package_path_invalid`, or whose manifest names no `main` | the same |

Lifted by the store, it starts again with Hew if it starts with Hew;
otherwise its next command starts it. Nobody turns it off and on. Only
the shell's refusal names count: text a plugin wrote never blocks it,
and a packaged plugin whose code cannot be read is stopped as before.

**Reloading.** `plugins-dev-changed` is a hint; the host reads the store
again whatever it says. With `manifest_changed: false` and no `problem`
it reloads that plugin: the realm is stopped (`unload` `reload`, open
calls answered `unavailable` as in any reload, compounds closed), the
commands of the stored manifest (refreshed by the shell) are registered
again, and the plugin starts again if it was running, starting, or
blocked by its last start, or if it starts with Hew. Storage writes on
their way are kept and land, and the reloaded plugin reads them. Two
notices before the host gets to them are one reload; a notice for a
plugin that is off or not installed starts nothing. A reload also
brings back a folder plugin that crashed, since the person saved its
folder. A marked change (`manifest_changed: true`) blocks it
(`needs_review`) through the store; a `problem` changes nothing in the
host (a running realm has its code already; the next start reads the
folder again). So a running folder plugin whose folder disappears keeps
running. A reload asked for meanwhile (`hew.plugin.reload`, which still
answers `{status: "reloading"}`) stops it, and its start is then refused
`folder_missing`: it is blocked with that reason (its commands answer
`plugin_unavailable`) until the folder is back and a call to one of its
commands starts it.

**Who owns a call.** A call from a socket client is the live bridge's: it
opens the compound for a mutating command, shows the busy notice,
completes the call, and asks the host only for the plugin's answer (the
forward router, `app/src/api/forwardRouter.ts`, read only where the
registry's `plugin-forward` coupling is on). A call from a realm, or from
the window itself, is the host's, which does the same work itself. A
plugin's own bus calls made while it serves a mutating command run
inside that command's compound.

**Storage.** `hew.storage` is one JSON object per plugin,
`plugins/<id>/storage.json`, 5 MiB in all; a write over that is refused
`storage_quota`. A key is 1 to 256 UTF-8 bytes (`storage_key_invalid`
past that; an empty key is a `TypeError`), and one value is at most
1,000,000 characters of JSON (`storage_value_too_large`), so a key and
a value always fit one 1 MiB message. A key that is not well-formed
text (a surrogate without its pair) is refused too: the SDK refuses it
`storage_key_invalid` before sending, and a raw message carrying one
stops the plugin, as one with an over-long key does (the host's message
check refuses both). A value that is not well-formed text cannot come
from the SDK (its JSON escapes a lone surrogate), but a raw message can
carry one: the host refuses it `storage_value_invalid`, in either scope,
before any store sees it, and the plugin runs on.
Writes are gathered for a quarter second and then made together, each
batch after the one before, so writes land in the order the plugin made
them; a read sees every earlier write, made or not, and a write that
fails rejects its own `set` or `delete`.

**Storage for the document.** `hew.storage.document` has the same calls
(`get`, `set`, `delete`, `list`, `onChange`), key and value rules and
refusal names as `hew.storage`, kept per document (see "Per-document
storage" for where and what it is not). The host follows the document,
not the window: `hew.plugin.documentId` is the document's own id, or
`null` while it has none, and `hew.lifecycle.on('document', fn)` runs
with the new id when it changes. Opening or making another document
switches every running plugin to it: writes on their way land under the
document they were made for, then the plugin is told. A document never
saved has no id: its storage is kept by the window's host, in memory, at
most 5 MiB per plugin (`storage_quota` past that); the first save that
gives it an id writes all of it under that id, key by key (overwriting
keys already there), and only then tells the plugin the id. A write that
fails there is kept, read as written, and tried again with the plugin's
next write. A document opened from a file with no place for an id (a
`.skp`) starts empty every time. A document closed with none open yet
(a `.skp` import closes the old document and opens the new one only
when the import ends) is the same kind of change: writes on their way
land under the closed document, the plugin is told `null`, and until
the next document opens its document storage is a throwaway in memory,
never the closed document's; the next open drops it. A close followed
by an open in the same moment (an ordinary open) tells the plugin once,
of the new document. A call the plugin made for one
document that reaches the host after another document was opened is
refused `document_changed`, with nothing read or written, and the SDK
rejects it as any storage refusal: the host never puts it in the new
document. The first save of a document is not such a change (its data
moves to the id the save gives), so a call made just before it lands
under the new id. A change another window makes reaches only a plugin
whose document it is (`storage_changed` with `scope: 'document'`), and
never the plugin's own storage listeners. On the wire a `storage`
message carries `scope` (`plugin` when absent), and `storage_reply` and
`storage_changed` carry it too; `hello` has `document_id` beside
`document` (the window's name for the document), and `{t: 'document',
document_id}` says it changed. The host counts document changes, the
document epoch: it goes up when a document is closed, when another is
opened or made, or when a saved document is saved under another id, and
stays at a first save. `hello` carries it as `document_epoch` and
`{t: 'document'}` as `epoch`. Every document `storage` message carries `epoch`, the one the
SDK had last heard when the plugin made the call (a non-negative
integer; a message without one, or a plugin-scope message with one,
breaks the protocol and stops the plugin), and the host refuses one
that is not its current epoch `document_changed`.

**What the host reports.** Each window's host reports every state change
of a plugin once (`enabled`, `activating`, `activated`, `crashed` with
its reason, `blocked` with its reason, `idle` after an idle unload,
`unloaded` with the reason for any other stop), and hands on its console
lines (those that reached the log) in one batch a second, at most 64 a
call, and the rest when the realm stops. On the desktop they go to
`plugin_report_state` and `plugin_console_append` (see "What the windows
report" and "Console"), fire and forget: a refusal is logged once and
never reaches the plugin. A refused state report does not count as
sent: the next report of that state goes out again, and a refused
`crashed` or `blocked` is tried once more by itself after 10 seconds
(once, not in a loop) if nothing was reported since. In every window they also go to
`app/src/plugins/hostState.ts`, which Library > Plugins reads on the web
(`hostStates()`, `subscribeHostStates`, `activity(id)`, the state
changes the host saw, oldest first, the last 500, `consoleLines(id)`, the
last 500, and `subscribeConsole`).

**Package files.** `hew.assets` reads files of the plugin's own package.
The host serves one file request of a plugin at a time, reads a path
named twice in one request once, puts at most 64 MiB in one answer, and
reads at most about 128 MiB a second for one plugin; a file over any of
these is answered missing.

## Engine behavior record

How this record was produced. The Chromium (Chrome 151) and WebKit
(Playwright, Safari 26.5 build) columns come from
`pnpm --dir app exec playwright test e2e/plugin-realm --project chromium --project webkit`
(plus `PROBE_SPIN=1 ... -g surface-spin` for the explicit-only row), run on
a tree whose parent is commit f7734a5 with the P0 change applied. The Linux
WebKitGTK column comes from `pnpm --dir shells/tauri e2e:build:probe` then
`xvfb-run pnpm --dir shells/tauri e2e:probe` (tauri-driver) on the same
tree. Each run writes `results/<project>.json`; the cells below are copied
from those files, shortened. The Firefox column is produced on demand with
`HEW_PROBE_FIREFOX=1 pnpm --dir app exec playwright test e2e/plugin-realm --project firefox`.
The macOS WKWebView and Windows WebView2 cells of the table below still
say "not run": the runs made on those two systems are recorded in the
paragraph after the table and have not been copied into it row by row.

Deviations from the proposed parent policy in the web runs: Vite's dev
server inlines a React-refresh preamble, so the Playwright spec adds the
SHA-256 of each inline script in the served document to `script-src`
alongside the boot hash; nothing else in the policy changes. The desktop
run uses the `desktop.probe` policy of `shells/csp/policies.json` unmodified.
The web runs also add `access-control-allow-origin: *` to responses so a
fetch from the opaque-origin realm can only fail by policy, not by CORS.

"pass" means the design's assumption holds. "recorded" means the cell is a
measurement, or the check could not establish a pass (the cell says why).
"fallback" names what the realm does on that engine instead; the
fallbacks are listed under "Fallbacks in force". The desktop run cannot
click, grant permissions, cut the network or count requests, so the rows
that need those are skipped or recorded as not exercised there.

| Row | Chromium | WebKit (Playwright) | Firefox | macOS WKWebView | Windows WebView2 | Linux WebKitGTK |
|---|---|---|---|---|---|---|
| boot-hash | pass | pass | not run | not run | not run | pass |
| worker-blob | pass | pass | not run | not run | not run | pass |
| worker-module-type | recorded: module worker does not run | recorded: module worker works | not run | not run | not run | recorded: module worker works |
| worker-env | pass | pass | not run | not run | not run | pass |
| worker-denials | recorded: Cache API absent in the worker, so the two Cache.add entries were not exercised; nothing allowed | recorded: nothing allowed; every block lacks a CSP violation report; caches.open("x") allowed (accepted); both Cache.add entries blocked | not run | not run | not run | recorded: nothing allowed; every block lacks a CSP violation report; caches.open("x") allowed (accepted); both Cache.add entries blocked |
| worker-wasm | pass | pass | not run | not run | not run | pass |
| worker-isolation | recorded: host=false frame=false worker=false sab=undefined | recorded: host=false frame=false worker=false sab=undefined | not run | not run | not run | recorded: host=false frame=false worker=false sab=undefined |
| eval-blocked | pass | pass | not run | not run | not run | pass |
| worker-spin-host-alive | pass | pass | not run | not run | not run | pass |
| surface-boot | pass | pass | not run | not run | not run | pass |
| surface-styles | pass | pass | not run | not run | not run | pass |
| surface-img-self | pass | pass | not run | not run | not run | pass |
| surface-navigate-remote | pass | pass | not run | not run | not run | recorded: loadCount=1; request count and frame URL are not observable on desktop |
| surface-navigate-self | recorded: loadCount 0; request for /?probe-escape=1 observed (the frame navigated to the host) | recorded: loadCount 0; request for /?probe-escape=1 observed (the frame navigated to the host) | not run | not run | not run | recorded: loadCount 1 |
| surface-click-activation | pass | recorded: writeText ok; readText refused (NotAllowedError); no clipboard permission API | not run | not run | not run | skipped: needs a driver (not available on desktop) |
| surface-webgl2 | pass | pass | not run | not run | not run | pass |
| surface-hit-regions | pass | pass | not run | not run | not run | skipped: needs a driver (not available on desktop) |
| offline-boot | pass | recorded as FAILED: setOffline(true) breaks the surface handshake on this engine (see rows that failed with no fallback); with all http(s) requests aborted instead, both handshakes completed and 0 requests were made | not run | not run | not run | recorded: offline not exercised (no network cut or request count on desktop); both handshakes completed |
| latency | recorded: worker p50=0.1 p95=0.2 ms; surface p50=0.1 p95=0.2 ms | recorded: worker p50=1 p95=1 ms; surface p50=0 p95=1 ms | not run | not run | not run | recorded: worker p50=1 p95=1 ms; surface p50=0 p95=1 ms |
| throughput | recorded: 1000 messages in 19.9 ms (1000 items) | recorded: 1000 messages in 16.0 ms (1000 items) | not run | not run | not run | recorded: 1000 messages in 10.0 ms (1000 items) |
| transfer | pass | pass | not run | not run | not run | pass |
| ipc-surface | recorded: not the desktop shell | not run | not run | not run | not run | recorded: no bridge globals, the parent page is unreadable, both bridge URLs blocked by `connect-src`; `webkit.messageHandlers.ipc` takes a message, and the shell does not act on one without its key (window title unchanged; the host page can change it) |
| ipc-background | recorded: not the desktop shell | not run | not run | not run | not run | recorded: the same as ipc-surface |
| ipc-worker | recorded: not the desktop shell | not run | not run | not run | not run | recorded: no bridge, no raw channel; both bridge URLs fail, with no policy violation reported inside a Worker on this engine |
| worker-under-coep | recorded: with the host isolated, the realm Worker and surface still start; frame and Worker are not isolated, no SharedArrayBuffer | not run | not run | not run | not run | not run (browser-only row) |
| surface-spin | recorded: HOST FROZEN: the page stopped answering while the spinning surface was alive (see fallbacks) | recorded: HOST FROZEN: the page stopped answering while the spinning surface was alive (see fallbacks) | not run | not run | not run | not run (explicit-only) |

**macOS and Windows runs.** The first two below were made on builds from
before the window guard, with plugin windows forced on, and neither
included a network listener. The third and fourth were made with the
guard.

- macOS WKWebView: the engine probe finished 10 pass, 11 recorded, 2
  skipped. Six hostile fixtures passed: the surface bridge test 20 of
  20, the WebRTC constructors throw, a Worker from the page, from a
  blob and from a `data:` address throws, and `serviceWorker` throws.
  Typing 30 characters into a Hew field against a page taking the
  focus held in 30 of 30 runs.
- Windows WebView2, in a virtual machine: the engine probe failed the
  two ipc rows, because the bridge is injected into frames. The surface
  bridge test passed 20 of 20. A frame that captured the invoke key on
  the unguarded probe build was refused its command by origin, and two
  further attempts with the real key ran no command. The typing test
  leaked in 0 of 30 runs.
- macOS app and Safari, with the window guard: the route check plugin
  (`plugins/examples/route-check`) was run against its listener, which
  counts connections. The listener heard its control and nothing from
  a window. The plugin tries fetch from the window and from a Worker, a
  nested Worker, the link, frame and meta-refresh routes, navigation to
  a remote address, and WebRTC from the window, a Worker and a child
  frame. Name lookups were not checked. In the macOS app the orbit key
  from a plugin window, the allow-changes, wider-permission and
  roll-back confirmations, and Save As with Cancel from a plugin window
  were driven and passed.
- Windows app, with the window guard: the app built from commit
  935af4b7 was run in a virtual machine with no GPU (Windows 11 Pro
  10.0.26100.1742, WebView2 159.0.4402.78) and driven over the
  webview's debug port. The route check plugin was run against its
  listener. A window that navigated itself to a remote address given by
  IP reached the listener: a TLS hello for `https` and a TCP connection
  for `http`. The same navigation by host name was tried once and
  cannot be judged without a packet capture. Every other route the
  plugin tries was silent. Name lookups were not observed, because
  nothing captured them. The install sheet showed its warning for a
  plugin with a window. The bridge rows ran no command. A gray
  rectangle showed under a plugin window. One machine; no real PC.

### Network routes from a plugin window

"Closed" means a listener heard nothing from the window and did hear
the same route from an unguarded page. "Unobserved" means the control
was silent too, so nothing is known. "Untested" means not run.

| Route | Chromium | Firefox | WebKit (Playwright) | Linux app, WebKitGTK 2.54 |
|---|---|---|---|---|
| fetch, XHR, WebSocket, EventSource, beacon | closed | closed | closed | closed |
| images, scripts, stylesheets, fonts, media, `object` | closed | closed | closed | closed |
| a Worker's requests | closed | closed | closed | closed |
| a Worker started from a remote address | unobserved | unobserved | unobserved | unobserved |
| WebRTC | closed by Hew's lock alone | closed | closed | the engine has none |
| link hints (`preconnect` by 17 routes, `prerender`) | closed by the guard | closed by the guard | closed by the guard | closed by the shell's switch; with the switch on, the guard's rows are unobserved |
| `prefetch` | closed | closed | unobserved | unobserved |
| `preload`, `modulepreload` | closed | closed | closed | closed |
| a frame added at run time | closed by the guard | closed by the guard | closed by the guard | closed by the guard |
| `<meta http-equiv=refresh>` at run time | closed by the guard | closed by the guard | closed by the guard | closed by the guard |
| the window navigating itself to a remote address | OPEN: the engine looks the name up and connects, and sends no request | closed | closed | closed |
| the window navigating itself to `data:` or `blob:` | closed by the host page's policy | closed by the host page's policy | untested | untested |
| the window navigating itself to Hew's own origin | open by design, web build only: one request to Hew's server | untested | open by design | no network: the origin is a custom protocol |
| name lookups | open by remote self-navigation: 500 of 500 names were looked up; the other routes' lookups are closed with the routes | untested | untested | untested |

The macOS app (WKWebView) and Safari have no column. Their one run used
the route check plugin, whose control is a plain request and not the
same route from an unguarded page, so "closed" as defined here does not
apply. No connection was heard on either, and name lookups were not
checked.

The Windows app (WebView2) has no column for the same reason. Its one
run, in a virtual machine, also used the route check plugin. The window
navigating itself to a remote address is open there as on Chromium: the
listener heard a TLS hello and a TCP connection at an address given by
IP. No other route was heard. Name lookups were not observed.

Before the guard, every link-hint route was open on all three web
engines and on WebKitGTK with the switch on, `prerender` sent a full
request on Chromium, and a run-time frame or meta refresh connected on
Chromium.

The open Chromium row has no closure. One window connected to 500
addresses from one loop, and 40 reopenings in 20 seconds all connected,
with no click. A name is the plugin's to compose, up to 253 characters.
`location` cannot be replaced, no `navigate` event fires, and
`frame-src 'none'` or `'self'` on the host page, a `csp` attribute, a
holder frame and a fenced frame do not stop the connection. A resolver
switch closes it only where a shell can pass one to the engine, which
was measured on Linux Chromium and not on WebView2.

### Untested

A row here was not run. It turns nothing off.

- macOS app (WKWebView): name lookups. With the current guard: the
  WebRTC-constructor, Worker and keyboard-focus fixtures, which passed
  before it; the route check heard no connection from WebRTC or from a
  Worker. Copy, Cut and Undo in a plugin's text field after their fix.
- Windows app (WebView2): a real PC; name lookups; a window navigating
  itself to a remote address by host name, tried once with no packet
  capture.
- Safari: name lookups.
- A phone browser: every network route above.
- Linux app on WebKitGTK older than 2.42: not run. Windows open there
  with the warning.
- Linux app with link preconnect left on and the current guard: the
  guard's 31 rows passed in the system's WebKitGTK MiniBrowser, where
  the engine does not fire speculative preconnect under automation. Not
  run in the app.
- First touch in a plugin window (see Focus): Chromium only. Firefox,
  WebKit, Safari on a tablet, real touch hardware and a pen were not
  measured.
- Name lookups on Firefox, WebKit, WebKitGTK, Safari and the macOS
  app.
- A plugin that allocates very large buffers in its own frame.
- Neither WKWebView nor WebView2 documents a setting that turns link
  hints off. WebKit has a private preference for preconnect and, on
  recent versions, honors content rule lists for hints; Chromium has a
  resolver flag Microsoft advises against shipping. None is used and
  none has been measured.

### Fallbacks in force

- All engines, worker-module-type: the boot script starts a classic Worker, never a module Worker. A module Worker from a blob URL in an opaque-origin frame does not run on Chromium.
- Chromium, worker-denials: the Cache API does not exist in the blob worker, so the two required `Cache.add` entries could not be shown blocked; the API being absent is accepted as the denial (nothing can be called), and the cell stays "recorded", not "pass".
- WebKit (Playwright) and Linux WebKitGTK, worker-denials: no `securitypolicyviolation` was reported for any entry, so the policy is not shown to be what blocked them (several blocks are fetch load failures, an invalid-URL error for relative URLs, or SecurityError). Accepted as denials in effect: `Cache.add` of a same-origin and of a remote URL, and every fetch/socket/IndexedDB entry, failed. `caches.open("x")` itself succeeds (an ephemeral per-realm Cache API); it is not a network or cross-plugin path.
- WebKit (Playwright) and Linux WebKitGTK, surface-navigate-remote: Linux only has the load count (1) and cannot show whether a request left; the WebKit run showed zero requests and a frame URL of `about:srcdoc`. The Linux cell therefore stays "recorded" rather than "pass".
- All engines, surface-navigate-self: the surface's own navigation to the host origin is not blocked by the sandbox (Playwright saw the `/?probe-escape=1` request). The realm must treat a surface navigation to a same-origin URL as reachable and rely on the host's own rules for that URL.
- All engines, surface-spin: a spinning surface script freezes the host page on both Playwright engines (the driver's evaluate gets no answer and the row never finishes). A surface cannot be assumed to run off the host's thread; the realm design must not rely on a frozen surface leaving the host responsive (kill by removing the frame is only possible when the host itself still runs).
- WebKit (Playwright), surface-click-activation: `navigator.clipboard.readText()` is refused (no permission API on this engine), so the read half is recorded, not passed.
- Linux WebKitGTK, ipc-surface and ipc-background: the engine's raw message channel (`window.webkit.messageHandlers.ipc`) exists inside a sandboxed realm frame and accepts a message. The frame has none of the shell's bridge (`__TAURI_INTERNALS__`, the invoke key) and cannot read the host page, and the shell dropped an invoke-shaped message that lacked its key. What keeps a realm frame from the shell's commands on this engine is therefore the key alone, so every desktop command a plugin feature adds checks the calling window's label and the plugin id on the host side, and consent is confirmed outside the webview. A realm Worker has no channel at all. On macOS WKWebView a realm frame has no bridge either, and a keyless post to the raw channel is ignored.
- Windows WebView2, ipc-surface and ipc-background: the shell's bridge (`__TAURI_INTERNALS__`, `window.ipc`, `chrome.webview`) is injected into every frame, sandboxed plugin frames included, and five of its names cannot be removed. The invoke key is not what protects the shell's commands there: reading the source, a frame could capture it. What stands between a frame and a command, by the same reading, is that a sandboxed frame's requests carry no usable origin, that only local pages are allowed any command, and that WebView2 delivers a frame's messages to a channel nothing listens on. In a virtual machine, a frame holding the real key was refused by origin once and ran no command in two more attempts. Hew adds two guards on every platform: its boot script, and a script the shell runs first in every frame, make the names the bridge depends on inert before any plugin code runs, in frames a plugin creates itself too. Both are built and pass on Chromium and on the Linux desktop. With the current boot script, in a virtual machine, the bridge rows ran no command. Not run: a real PC (see Untested). Plugin windows are on.
- Chromium, a plugin window's page: the frame policy's `webrtc 'block'` is ignored, and before Hew's lock a page could send text of its choosing to any address in WebRTC's connection checks. With `RTCPeerConnection`, `webkitRTCPeerConnection`, `RTCDataChannel`, `RTCSessionDescription` and `RTCIceCandidate` locked by the boot script, a listener received nothing, from the page, from a frame the page made, or from a Worker. The lock is the only barrier on this engine. WebKitGTK exposes no WebRTC to the page.
- Linux WebKitGTK, a plugin window's page: a Worker started by the page had a working Cache API that was shared between plugins and outlived an uninstall, so a page starts no Workers on any engine (`worker-src 'none'` in the window's frame policy). A `<link rel="preconnect">` added by script opened a connection to a
host of the page's choosing, sending nothing, on this engine and on
every web engine. Hew's guard keeps such a link out of the document on
every engine ("What a page's document may not hold"), and the desktop
app also turns link preconnect off in its webviews. Where it cannot
(WebKitGTK older than 2.42) only the guard stands in the way: plugin
windows still open, with a warning.
- Chromium and Linux WebKitGTK, keyboard focus: `inert` on a frame does not stop the page's own `focus()`. Hew's boot script makes the focus calls do nothing while the window is not in use, returns any focus a page still takes, and stops the plugin the third time it takes it from the person's typing. Typing 30 characters into a Hew field against a page taking the focus every 20 ms: on the Linux desktop none reached the page in any run and 1 to 4 were lost to both; on Chromium at most 1 reached the page in 110 runs. The limit Hew holds to is 3 keys before the plugin is stopped.
- A plugin window's script-made navigation to a remote address: Chromium (web) opens a TCP connection, with a TLS hello for `https`, and sends no request. The Windows app, in a virtual machine, connects the same way to an address given by IP. Firefox (web), WebKit and the Linux desktop (probe) open none. A link hint, a frame and a `<meta http-equiv>` added by script, which before the window's guard reached the network (preconnect on Chromium, Firefox, WebKit and unguarded WebKitGTK; `prerender`, `<iframe>`, `<frame>` and meta refresh on Chromium), no longer do in the runs recorded. See "What a window can still reach" under "Windows".
- macOS WKWebView: the three checks above (WebRTC, Workers and storage,
  keyboard focus) passed on a build from before the window guard and
  have not been repeated with it (see Untested). With the guard, a
  listener heard no connection from a window. Plugin windows are on.
- Cross-origin isolation is not used on any engine: the host sends no COOP/COEP, `hew.supports("wasm.threads")` is false everywhere, and a Worker is required on every engine (no `background.worker` fallback).

### Rows that failed with no fallback

- WebKit (Playwright), offline-boot: the stage's procedure (Playwright `setOffline(true)`) breaks the surface handshake on this engine (`surface-boot` timed out; `boot-hash` passed). The stage specifies no fallback for this row. A substitute run that aborts every http(s) request instead completed both handshakes with zero requests, and that outcome is kept as evidence, but the row is recorded as failed as specified and needs the maintainer's call (accept the substitute procedure, or find a different offline emulation for this engine).
- Linux WebKitGTK, offline-boot: no network cut or request counting is available in the desktop run, so the zero-request criterion was not tested there.
