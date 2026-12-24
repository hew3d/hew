/**
 * The words of the desktop shell's plugin dialogs — the one source for the
 * titles, bodies and buttons of its native confirmations and file panels
 * (docs/LOCALIZATION.md "Native menus").
 *
 * The shell words every plugin dialog itself, so the page can never put
 * words in a native question. `scripts/i18n-menus.mjs` generates
 * `shells/tauri/src-tauri/locales/dialog.<locale>.json` from this table and
 * the gettext catalogs; `preview_only/dialog_labels.rs` reads them. The
 * English here must equal what `plugin_host`'s builders say
 * (`consent.rs` `english_template`); the shell's tests compare them.
 *
 * The generator reads this file by its shape, as it reads `nativeMenu.ts`:
 * one `'key': msg\`Text\`` per line. `{name}` is a value the shell fills
 * in; a plural is written as ICU and split into one line per category.
 */

import { msg } from '@lingui/core/macro'
import type { MessageDescriptor } from '@lingui/core'

export const DIALOG_TEXT: Record<string, MessageDescriptor> = {
  'title.install': msg`Install this plugin?`,
  'title.install_again': msg`Install this plugin again?`,
  'title.update': msg`Update this plugin?`,
  'title.review': msg`Allow this plugin's changes?`,
  'accept.install': msg`Install`,
  'accept.update': msg`Update`,
  'accept.allow': msg`Allow`,
  'unsigned': msg`Unsigned. Hew cannot tell who made this.`,
  'shows_windows': msg`Shows its own windows and panels`,
  'listed_at': msg`From the Hew plugin list. Published at:`,
  'folder_can_change': msg`The files in this folder can change after you install.`,
  'folder_kept': msg`Your folder and its files are left as they are.`,
  'replaces': msg`Replaces:\n{name} v{version}\nHew cannot check it is the same author.`,
  'reinstall': msg`Replaces the installed copy of v{version}.`,
  'review_permissions': msg`This plugin's folder now asks for different permissions.`,
  'review_startup_added': msg`This plugin now starts with Hew.`,
  'review_consent_text_changed': msg`This plugin's name or description changed.`,
  'review_authority_changed': msg`A command in this plugin now needs different permission.`,
  'review_command_name_taken': msg`A command in this plugin has the same name as one in another plugin.`,
  'review_command_name_taken_clash': msg`A command in this plugin has the same name as one in another plugin.\nCommand:\n{command}\nOther plugin:\n{other}`,
  'review_id_changed': msg`This plugin's folder now names a different plugin.`,
  'review_manifest_unreadable': msg`This plugin's hew-plugin.json can't be read.`,
  'review_requirements_unmet': msg`This plugin now needs a Hew version or other plugins that aren't here.`,
  'permission.model.read': msg`Read the model: every object, component, material, tag, and attribute`,
  'permission.model.write': msg`Change the model: draw, move, delete, and edit geometry`,
  'permission.attributes.write': msg`Store its own data on parts, materials, and the document`,
  'permission.attributes.write.namespace': msg`Store data under the "{namespace}" namespace`,
  'permission.view': msg`Change the selection, hide and show parts, and move the camera`,
  'permission.documents.save': msg`Save, export, and import files`,
  'permission.documents.discard': msg`Close or revert documents`,
  'permission.documents.other': msg`Act on every open document, not only the current one`,
  'permission.files': msg`Ask you to pick files, and save files you choose`,
  'permission.clipboard': msg`Read and write the clipboard`,
  'permission.library': msg`Add to and change your Library`,
  'summary.id': msg`ID: {id}`,
  'summary.from_file': msg`From file:\n{file}`,
  'summary.dev_folder': msg`Developer folder:\n{folder}`,
  'summary.was_named': msg`It was named:\n{name}`,
  'summary.new_since': msg`New since v{version}:`,
  'summary.no_longer': msg`No longer asks for:`,
  'summary.starts': msg`Starts with Hew.`,
  'summary.now_starts': msg`Now starts with Hew.`,
  'summary.it_can': msg`It can:`,
  'summary.keeps': msg`It keeps:`,
  'summary.later': msg`May ask for later:`,
  'summary.plugin_says': msg`The plugin says:\n{reason}`,
  'summary.goes_back': msg`Goes back from v{from} to v{to}.`,
  'summary.goes_forward': msg`Updates from v{from} to v{to}.`,
  'summary.will_be_able': msg`It will be able to:`,
  'summary.also_able': msg`It will also be able to:`,
  'summary.removes': msg`Removes the plugin, its earlier version, and everything it saved.`,
  'summary.turned_off': msg`These plugins need it and will be turned off:`,
  'title.grant': msg`Allow more for this plugin?`,
  'title.enable': msg`Turn on this plugin?`,
  'accept.enable': msg`Turn On`,
  'title.uninstall': msg`Uninstall this plugin?`,
  'accept.uninstall': msg`Uninstall`,
  'title.rollback': msg`Roll back this plugin?`,
  'accept.rollback': msg`Roll back`,
  'title.dev_mode': msg`Turn on developer mode?`,
  'body.dev_mode': msg`Hew will run plugin code straight from a folder, where the files can change at any time. Turn this on only if you are writing a plugin.`,
  'cancel': msg`Cancel`,
  'summary.unreadable': msg`Hew cannot read this plugin's record. Removes the plugin and everything it saved.`,
  'warning.window_can_send': msg`This plugin opens a window. A plugin's window may be able to send what the plugin reads to the internet without asking you.`,
  'summary.more': msg`{count, plural, one {…and # more} other {…and # more}}`,
  'panel.save': msg`{name}: save a file`,
  'panel.open': msg`{name}: open a file`,
  'panel.open_many': msg`{name}: open files`,
  'picker.package.title': msg`Install a Plugin`,
  'picker.package.filter': msg`Hew plugin`,
  'picker.folder.title': msg`Install from a Developer Folder`,
}
