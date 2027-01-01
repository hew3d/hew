# Hew — Localization

Hew's interface is written in English and translated through gettext
catalogs. The English text in the source code is the key. A command
extracts every string into one `.po` file per language, translators fill
those files in, and the app loads the catalog for the language the user
picks. This document covers the three jobs that touch it: writing UI
text, translating it, and adding a language.

## What is translated

The desktop and web app: menus, panels, dialogs, tooltips, accessibility
labels, tool prompts, the Measurements box, error messages, the Settings
window, Shop Mode, and the Print dialog. The native macOS menu bar is
generated from the same catalogs.

Not translated, by design:

- The headless API, the MCP server, `hew-cli`, the API reference, and log
  output. These are developer surfaces and stay English.
- The `.hew` file format. Names a user types, tag names, material names,
  and scene names are stored verbatim and never pass through a catalog.
  Defaults the app invents are stored as identifiers and translated only
  when shown.
- Keyboard shortcuts, command IDs, tool IDs, and file names.
- The product name.

The website and the user guide are a separate project and are English
today.

The model viewer for other websites (`<hew-viewer>`) is translated, but
not through the catalogs. Its bundle can't carry them, so it has a table
of its own; see [The embedded viewer's strings](#the-embedded-viewers-strings).

## Writing UI text

Every user-facing string in `app/src` goes through a Lingui macro. Three
forms cover everything:

```tsx
import { t, msg } from '@lingui/core/macro'
import { Trans } from '@lingui/react/macro'

// Attribute or plain TypeScript value
<button title={t`Push/Pull`}>…</button>

// JSX content, including markup inside the sentence
<p><Trans>That face has no usable area. Pick a different face.</Trans></p>

// A module-level table resolved later, at render time
const NAME = msg`Follow Me`
```

Counts use ICU plural syntax inside the message so each language supplies
its own forms:

```tsx
import { plural } from '@lingui/core/macro'

plural(count, { one: 'Moved # object', other: 'Moved # objects' })
```

Rules:

- Keep whole sentences in one message. A translator cannot reorder
  fragments that are concatenated in code.
- Named placeholders over positional ones. `t\`Could not open ${fileName}.\``
  gives the translator a name to keep.
- When one English word has two meanings, add a `context`: `t({ context:
  'tool', message: 'Line' })` and `t({ context: 'noun', message: 'line'
  })`. Line the tool, Scale the tool, Model the root, Move the command,
  and Open the verb are the known cases.
- Add a `comment` when the words alone do not say where the string
  appears or what a placeholder holds: `t({ comment: 'Units dropdown
  label', message: 'Architectural' })`.
- Numbers and dates go through `formatNumber` and `formatRelativeTime` in
  `app/src/i18n`, which wrap `Intl.NumberFormat` and
  `Intl.RelativeTimeFormat` for the active locale. Never `toFixed` on a
  number a person reads.
- Strings in `crates/` stay English. Typed error codes cross the WASM
  boundary and `app/src/kernelErrors.ts` holds the translated copy for
  each code; a new kernel error variant without an entry there fails the
  existing exhaustiveness test.
- Undo and redo labels for kernel-derived entries come from the structured
  `kind` on each history entry, not from the English `label` field. Add a
  new kind's message to the table in `app/src/i18n/historyLabels.ts`. A
  transaction the UI itself labels (a tool's draft commit, a batch repair)
  passes its label through `t` at the moment it is created, so the entry
  reads in the language the user was working in; the headless API sees
  that same text.

The lint rule `lingui/no-unlocalized-strings`, run by Oxlint through
`pnpm --dir app lint`, fails `scripts/verify.sh` on any string literal that
bypasses the macros. CSS values, identifiers, storage keys, log calls, and
test files are exempt in `app/.oxlintrc.json`; add an exemption there
rather than disabling the rule inline. The rule checks only `placeholder`,
`alt`, `aria-label`, and `value` among native attributes, so the same lint
script runs `scripts/i18n-lint-gaps.mjs`, which fails on a literal
`title="…"` tooltip. Single lowercase words (`'projected'`) are also below
the rule's radar by configuration, so read what you write.

After adding or changing text, run:

```sh
pnpm --dir app i18n:extract
```

This rewrites `app/src/locales/<locale>/messages.po` for every locale,
adding new entries and marking changed ones. Commit the catalogs with the
code. `scripts/verify.sh` runs the extract itself and fails if it changes the
catalogs.

Changing the English wording of a message changes its key, so the entry
loses its translations in every language and comes back as untranslated.
That is intended: a wording change is a meaning change until a translator
confirms otherwise. Fixing a typo in English costs the same, so batch
copy edits.

## Translating

Catalogs live at `app/src/locales/<locale>/messages.po`, one file per
language, in gettext format. Each entry has the English source, the
translation, the file and line it came from, and any comment the
developer attached:

```po
#. Units dropdown label
#: src/settings/units.ts:58
msgid "Architectural"
msgstr "建築"
```

Any gettext editor works. Poedit is free and shows source, translation,
and comments side by side. Translation platforms such as Weblate read the
same files; Hew does not run one today.

Working rules:

- Match the terms SketchUp's localized edition uses for the same tool or
  concept. Hew's users come from SketchUp and should recognize every
  word. Keep a glossary in `docs/i18n/glossary-<locale>.md` and add to it
  as decisions are made.
- Keep every placeholder exactly as it appears in the source. `{fileName}`
  stays `{fileName}`. Reorder freely around it.
- Keep ICU plural structure. Languages with one plural form still need the
  `other` branch.
- Leave an entry empty rather than guessing. An empty translation falls
  back to English in the app; a wrong one does not.
- Do not translate the product name, file extensions, shortcut keys, or
  API identifiers quoted in messages.

Submit translations as a pull request that changes only the `.po` file
and the glossary. The pull request title is `i18n(<locale>): …`. The
translator's name goes in the catalog header's `Last-Translator` field
and in the changelog entry for the release that ships the update.

To update a language that is already offered, run `pnpm --dir app
i18n:check --list` on a current checkout. It names every message that
has no translation yet, which are the entries with an empty `msgstr` in
the catalog. A partial update is welcome; the rest stays in English.

To see the result in the app, run the dev server with the catalog in
place and pick the language in Settings. The dev server compiles catalogs
on the fly; no build step.

### The embedded viewer's strings

The `<hew-viewer>` bundle keeps its strings in
`app/src/viewer/embedStrings.ts`, one entry per shipped locale with about
twenty short strings: the buttons, the five error messages, and the
default names for unnamed parts. The same viewer inside the Library takes
its text from the catalogs, so most of these strings exist in both places
and should read the same in both.

- Every shipped locale needs every key, written out in full.
  `embedStrings.test.ts` fails when a key is missing or blank; nothing
  falls back to English key by key.
- `{n}` in `Object {n}` and its siblings is the part's number. Keep it;
  the test fails when it is lost or added.
- Use the catalog's wording for a string that is in both.

A pull request that updates a language may change this file along with
the `.po` file and the glossary.

## How the app picks a language

**Settings ▸ General ▸ Language** offers System default plus every shipped
language. It is stored in `localStorage` under `hew.settings.language` and
synced across windows the same way the units and theme settings are.

System default resolves the browser's or OS's preferred languages in
order against the shipped set and falls back to English. An explicit
choice is never overridden by the system locale. Switching languages
re-renders the open windows, updates the document language attribute,
and rebuilds the native menu without reloading or touching the model.

A language is first offered when its catalog is complete. After that it
may lag behind the source. Hew adds and rewords text in every release,
and a release does not wait for translators: a message with no
translation shows in English, in the app and in the native menus, until
the catalog catches up. `pnpm --dir app i18n:check` prints how much of
each shipped catalog is translated, and `pnpm --dir app i18n:check
--list` names every untranslated message. Neither fails the verify gate
on a gap.

A catalog that is not offered yet can be tested locally by adding its
locale to `SHIPPED_LOCALES` in `app/src/i18n/locales.ts` on a branch.

### Pseudo-locale

With Debug mode on (Settings ▸ Advanced), the language list also offers
`pseudo-LOCALE`. It is generated from the English catalog at compile time:
every string gets accented letters, bracket markers, and thirty percent
padding, so `Push/Pull` renders as `⟦ Þûšh/Þûĺĺ... ⟧`. Anything still
in plain English was never wrapped. Anything clipped or overflowing is a
layout bug. Run the app in it after any sweep of UI text.

### Numbers, units, and dates

The decimal mark in a measurement follows **Settings ▸ Units ▸ Decimal
mark** (`settings/decimalMark.ts`), not the locale directly. The setting
is Automatic, Period, or Comma. Automatic formats 1.5 with the active
locale and takes Comma if the result holds a comma, so German and Russian
give Comma and English, Arabic, and Japanese give Period. It does not
read the OS region. Lengths, areas, volumes, and angles are written with
that mark and without grouping. Counts of things ("1,234 objects") keep
the active locale's format, grouping included. Plugins format numbers by
the active locale, whatever the setting says.

A typed value accepts a period or a comma as the decimal mark with either
setting. Where a box takes a list (a rectangle's two sides, a scale on
two or three axes, a chamfer's two distances), a semicolon always
separates the values. A comma separates them only when the mark is a
period; when the mark is a comma, a typed comma is the decimal mark.

A hint or message that shows a list takes the example as a placeholder
(`{pair}`, `{grid}`), which the app fills with the separator in use:
`6,3` or `6;3`. Keep the placeholder in the translation and do not write
a list example into the text.

Catalog text that states a fixed number, such as "at least 0.001 mm", is
written by the translator in the locale's format and does not follow the
setting.

On first launch the length unit defaults from the region: millimeters for
Japan, meters for other metric regions, architectural feet and inches for
the United States, Liberia, and Myanmar. A persisted choice is never
replaced.

Relative times ("2 minutes ago") and absolute dates use the active
locale's `Intl` formats.

The date on a printed page uses the UI language. The system's region
sets the format only when its language is the UI language: an English UI
on a British system prints the day first, and an English UI on a
Japanese system prints an English date.

### Keyboard and input methods

Tool shortcuts are letters, as in SketchUp: the letter the keystroke
produced wins when it is a plain ASCII letter, so the key cap the tool
rail shows is the one that works on AZERTY and Dvorak too. When the
keystroke produced no ASCII letter (an idle IME yielding a full-width
character, a dead key, a non-Latin layout) the physical key position
stands in. Digits follow the same rule (the produced digit, else the
physical digit key). The keymap (`app/src/keymap/chord.ts`) applies this
to every shortcut, including the ones a person binds in Settings ▸
Keyboard shortcuts. Option/Alt combinations are never bare-letter shortcuts. While
an input method editor is composing, the global shortcut handler, the
viewport, the Measurements box, the command palette, and every text
field's Enter/Escape/arrow handling ignore the keystroke, including the
confirming Enter WebKit delivers after composition ends. The Measurements
box reads ASCII digits; with a Japanese IME, toggle to direct input to
type a length, as in SketchUp.

Text that is created at a moment rather than rendered, such as a toast or
a tool's status hint, stays in the language that was active when it was
made until it is next refreshed.

Palette search normalizes the query and the candidate labels with NFKC
and case folding, so full-width and half-width input match. Translated
tool names and English tool names both match at the same rank. Hiragana
and katakana are not treated as equivalent.

## Adding a language

1. Add the BCP 47 tag to `ALL_LOCALES` and its name, written in that
   language, to `LOCALE_NAMES` in `app/src/i18n/locales.ts`. The Settings
   list shows every language in its own script.
2. Run `pnpm --dir app i18n:extract`. A new, untranslated
   `app/src/locales/<locale>/messages.po` appears.
3. Translate, as above.
4. When the catalog is complete, add the tag to `SHIPPED_LOCALES` in the
   same file; `pnpm --dir app i18n:check` now reports its coverage. Run
   `pnpm --dir app i18n:menus` to generate
   `shells/tauri/src-tauri/locales/menu.<locale>.json`, commit it, and
   add it to `MENU_LOCALES` in `shells/tauri/src-tauri/src/menu_labels.rs`
   so the shell embeds it. `nativeMenuParity.test.ts` fails if the three
   lists disagree or the JSON is stale. Add the locale's entry to
   `EMBED_STRINGS` in `app/src/viewer/embedStrings.ts` in the same change;
   `embedStrings.test.ts` fails for a shipped locale without one.
5. Add a changelog entry naming the translator.

### Right-to-left languages

A locale whose script runs right to left mirrors the interface. Arabic
(`ar`) is the first. `app/src/i18n/direction.ts` lists the right-to-left
languages and sets `dir` and `lang` on `<html>` each time a catalog is
activated, so switching language mirrors the layout without a reload.

Anything that follows reading direction is styled with CSS logical
properties (`padding-inline-start`, `inset-inline-end`,
`text-align: start`), never with `left` and `right`. Three things do not
follow reading direction:

- Numbers, dimensions, shortcut chips, and file paths read left to right
  in every language. Wrap them in `.hew-ltr`, or in `.hew-numeric` for a
  live readout.
- The viewport stays as it is, and so does anything positioned from
  pointer or projected pixel coordinates.
- An icon that points along the reading direction, such as a back arrow
  or a disclosure chevron, takes `.hew-flip-icon`. A component that has
  to choose an icon or invert a drag delta reads `useIsRtl()` or
  `horizontalSign()`.

Arabic keeps Western digits. No Arabic font is bundled: the interface
uses the first of IBM Plex Sans Arabic, Cairo, Noto Sans Arabic, and Noto
Naskh Arabic that is installed, then the system font. The pseudo-locale
has no right-to-left variant.

## PDF text by script

Save PDF and headless `hew.print.pdf` embed a font only when a document
has text that the built-in PDF fonts cannot write and a bundled font
can. All of the document's text then moves from Helvetica to the bundled
fonts. The font files are in `app/src/assets/pdf-fonts`. Japanese is the
one script drawn from a font that is not bundled: the desktop app and
`hew-cli` look for a Japanese font installed on the machine.

| Script | In a PDF | Font |
|---|---|---|
| Latin, Greek, Cyrillic | Selectable text | Helvetica when every string is Western European; otherwise Noto Sans |
| Arabic | Selectable text | Noto Sans Arabic |
| Japanese | Selectable text in the desktop app and `hew-cli`, regular and bold. An image in the web app. With no usable font installed: an image on desktop, empty boxes in `hew-cli` with a `warnings` entry | Installed on the machine: Hiragino Sans on macOS, Yu Gothic on Windows, Noto Sans CJK JP on Linux, each with fallbacks |
| Chinese | As Japanese, with Japanese character forms. A string with a character the Japanese font lacks falls back whole | The same installed Japanese font |
| Full-width punctuation and enclosed or squared characters, such as （） 、 ① ㎜ | As Japanese, with or without kana or kanji nearby, when the font of the surrounding text lacks the character | The same installed Japanese font |
| Hebrew, Korean, Thai, and other symbols the fonts lack (such as ✓) | Image in the app; empty boxes headless, with a `warnings` entry | None |

The first installed family on the list for the operating system that
passes a check is used for the whole print. The lists:

| OS | Families, in order |
|---|---|
| macOS | Hiragino Sans, Hiragino Kaku Gothic ProN, Arial Unicode MS |
| Windows | Yu Gothic, Meiryo, MS PGothic, MS Gothic |
| Linux | Noto Sans CJK JP, Noto Sans JP, IPAexGothic, IPAGothic, VL Gothic, TakaoGothic, Droid Sans Japanese, Droid Sans Fallback |

The check rejects a font whose license flag forbids embedding, one that
lacks common kana, kanji or punctuation, and one that fails a trial
embed. A family with one weight prints bold text in regular. Only the
characters a document uses are embedded. The same document can print in
different Japanese fonts on different machines, and nothing in the PDF
result or the interface names the font; the desktop app's log does.
A document with one of the full-width or enclosed characters uses the
installed font even when it has no other Japanese text: `M6（8）` and
`①` are selectable text on a desktop with a Japanese font. The
characters are those in U+2460 to U+24FF, U+3000 to U+30FF, U+3200 to
U+33FF, U+FE30 to U+FE4F and U+FF00 to U+FFEF, full-width Latin letters
such as Ａ included. A character Noto Sans or Noto Sans Arabic already
has is still drawn from that font.
With the interface in Japanese, the page date is Japanese, so every
desktop print uses the installed font.

Adding a bundled script takes two font files and one row in the face
table in `crates/pdfwrite`. No Japanese font is bundled.

## Native menus

The macOS menu bar is built in Rust in `shells/tauri/src-tauri/src/main.rs`
from menu IDs. Every label is a lookup into
`shells/tauri/src-tauri/locales/menu.<locale>.json`, which
`pnpm --dir app i18n:menus` generates from the one label table in
`app/src/i18n/nativeMenu.ts` and the gettext catalogs, so a translator
never edits Rust and the HTML menu bar and the native one share entries.
The shell embeds one file per shipped locale at compile time, plus the
pseudo-locale's as a debug aid.

When the app activates a locale it tells the shell, which relabels every
item in place (IDs, accelerators, check states, and enabled states
survive) and writes the locale to a one-line `language` file in the app
config directory. The next launch reads that file before building the
menu, so the menu bar is in the right language from its first frame. An
unshipped locale shows English menus; the pseudo-locale shows its own
bracketed labels.

Menu labels are plain text with no placeholders. File names in the
Recent menu and window titles are shown verbatim.

## Plugin text

Text on a plugin screen is one of three kinds, and the kind decides
whether it is translated.

**Text for the person using Hew is translated.** Every label, button,
notice, and question on the Plugins side of the Library, in Settings ▸
Plugins, on the install sheet, and in Shop Mode's Plugins sheet goes
through the catalogs like any other UI text.

**Text for a plugin's author stays English.** Manifest errors, `when`
errors, the refusals a plugin's code reads, and console and log lines
are read by someone debugging a plugin, who will search for the exact
words. Each such literal carries a line-level lint disable that says so.

**A refused package shows both.** The person sees one translated line,
"This plugin can't be installed. Its package has a problem its author
needs to fix.", with the English explanation under it to pass on. When
the person can fix the problem without editing the package (Hew is too
old, the plugin is blocked, a plugin it needs is missing, the file is
too large or is not a package), the whole message is translated.

A plugin's own strings, the ones its author wrote, are not in Hew's
catalogs. A plugin ships its own translations; docs/agents/PLUGINS.md
"Languages" describes that.

### The native dialogs

On the desktop, the questions Hew asks before it installs, updates,
turns on, rolls back, or removes a plugin are system dialogs built by
the shell, and so are the titles of a plugin's open and save panels. The
page sends the shell a code and its arguments and never the words, so a
page cannot reword the question.

The words come from
`shells/tauri/src-tauri/locales/dialog.<locale>.json`, generated by
`pnpm --dir app i18n:menus` from the label table in
`app/src/i18n/dialogText.ts` and the catalogs, the way the menu files
are. A plural is one line per plural category, written `key#one`,
`key#other`. The shell uses the language it saved for the menu bar. A
translator edits the catalog and never these files.

Rust reports each permission line and each install error to the page as
a code and its arguments. `app/src/plugins/permissionCopy.ts` holds the
page's wording, and `app/src/plugins/messageCoverage.test.ts` fails when
Rust can return a code that has no message.

## Checks that run in `scripts/verify.sh`

- `lingui extract` changes nothing in `app/src/locales`.
- `i18n:check` reads every shipped catalog and prints its coverage. An
  untranslated entry does not fail the gate; a shipped locale whose
  catalog cannot be read or holds no messages does.
- Oxlint with the Lingui rules reports nothing.
- The generated native-menu JSON matches the catalogs.
- `embedStrings.test.ts` finds every key of the embedded viewer's table
  in every shipped locale.
- Playwright runs pinned to English; one smoke test runs in the
  pseudo-locale and screenshots the main surfaces.
