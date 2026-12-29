---
title: "Plugins"
description: "Find, install, update, and remove plugins, and see what a plugin can and cannot do once it runs."
order: 15.5
---

A plugin is an add-on made by someone other than Hew. It can add commands to the menus, buttons to a toolbar, a window of its own, pages to a print job, and file formats to import and export. Nothing runs until you install a plugin, and each one can do only what you allowed when you installed it.

Plugins are managed in one place: the **Plugins** side of the Library window. Open the Library (`⇧L`, or the Library entry at the bottom of the tool rail) and choose **Plugins** in the switch at the top. **Window ▸ Plugins**, **Plugins** in the command palette, and **Settings ▸ Plugins ▸ Manage plugins…** all open the same place.

![The Plugins side of the Library, with one plugin installed and selected, showing its On switch and its Uninstall button](/docs/plugins-library.webp)

## Find a plugin

**Hew plugin list**, in the sidebar under **Get plugins**, shows the plugins Hew knows about. Search by name, switch between grid and list, and use the **Not installed** chip to hide what you already have. Select a plugin to read its description, its author, and what it would be able to do.

Hew fetches the list when you open Plugins, and when it starts if you have a plugin from the list installed. **Refresh** fetches it again. If the list can't be reached, Hew shows the last copy it has and says when that copy was fetched.

The list is a list, not a store. Each package stays on its author's own site. The list records one exact copy of every version, and Hew installs that copy or nothing: a package that differs from the recorded one by a single byte is refused.

## Install a plugin

Press **Install** on a listed plugin. A sheet titled **Install *name*?** shows the plugin's name and ID, where it comes from, and a line for everything it will be able to do. Read the lines. **Cancel** has the focus, so pressing `Enter` installs nothing; click **Install** to go ahead.

![The install sheet for Manifest Only, showing its version, where it came from, what it can do, and Cancel and Install buttons](/docs/plugins-install-sheet.webp)

The desktop app then asks once more in a system dialog. That second question comes from outside the page, where no web content can answer it for you.

A plugin that needs a newer Hew, or needs another plugin you don't have, shows **Install** grayed with the reason beside it.

### Install from a file

A plugin that isn't on the list comes as a `.hewplugin` file. Choose **Install… ▸ From file…** above the installed list, or **Install from a file…** at the bottom of the sidebar, and pick the file. The same sheet appears, with one more line: "Unsigned. Hew cannot tell who made this." Hew checked nothing about who wrote the file, so install it only if you trust where you got it.

If the file is damaged, or needs something you don't have, a red notice appears in place of the sheet and says what is wrong. When the missing piece is a plugin that is on the list, its name is a link to it.

Dropping a `.hewplugin` file on the Hew window does not install it. Hew shows "Plugins are installed from the Library." with an **Open Plugins** button that takes you there.

## What a plugin is allowed to do

The install sheet lists permissions in plain words. These are all of them:

| The sheet says | What it means |
|---|---|
| Read the model: every object, component, material, tag, and attribute | The plugin can see everything in the open model. |
| Change the model: draw, move, delete, and edit geometry | It can edit the model. Each command it runs is one step in Undo. |
| Store its own data on parts, materials, and the document | It can attach its own notes to things in the model, such as a part number. These are saved in the model file. |
| Change the selection, hide and show parts, and move the camera | It can change what you see and what is selected. |
| Save, export, and import files | It can save the model and bring files in, to places you choose. |
| Close or revert documents | It can close the model or throw away unsaved changes. |
| Act on every open document, not only the current one | It can reach your other open models. |
| Ask you to pick files, and save files you choose | It can open a file dialog. It never sees your folders, only the file you pick. |
| Read and write the clipboard | It can read what you copied and copy text of its own. |
| Add to and change your Library | It can save items to your Library and edit them. |

"It asks for no permissions." means the plugin can add menu items and show its own window, and nothing else.

Some plugins list permissions under **May ask for later**. Those are off after the install. Turn one on under **It may ask for more** on the plugin's Overview, or wait for the plugin to ask while you use it. Either way Hew asks you first. Turning one off asks nothing and takes effect at once.

## What a plugin cannot do

A plugin gets no permission for the internet, and none can be given to it. A plugin that wants to show you a web page has to ask: Hew shows the whole address, and nothing is sent until you press **Open**.

A plugin that opens a window is the exception to know about. In Chrome, Edge, and other Chromium browsers, a plugin's window can send out what the plugin is allowed to read, without asking you. Hew cannot stop it there. Firefox and the Linux app were tested and do not allow it. In Safari and the Mac app a test heard no connection from a plugin's window, but it did not check name lookups, which can carry data too. The Windows app and phone browsers have not been tested. Until that testing is finished, Hew treats Safari and the Mac and Windows apps as if a window might send data out. The Linux app does the same on an older system where it cannot switch that route off.

Hew tells you when this applies. For a plugin that opens a window, the install sheet carries a warning in every browser and app where the window could send data out, and the plugin's Overview keeps the same line afterward. A plugin with no window can't do this anywhere, and its sheet has no such warning.

On the Hew plugin list, a person reads the code of every version that has a window before it is offered. A file from somewhere else has had no such reading. Install a plugin that opens a window only if you trust who made it.

A plugin also cannot:

- read or write files, except the one you pick in a dialog it opens;
- see another plugin's data;
- install, update, or remove a plugin, itself included;
- run when it is turned off.

## While a plugin works

A command that changes the model takes the model for itself until it finishes. A notice at the top of the window names the plugin, and **Cancel** stops the command and puts the model back. See [While a plugin runs](/learn/interface/#while-a-plugin-runs).

If a command fails, Hew says so in a notice and the plugin keeps running; its other commands still work. A plugin that stops altogether shows **Stopped** on its row. Turn it off and on to start it again.

Click a plugin's command while the plugin is still starting and the command runs as soon as the plugin is ready.

The **Console** and **Activity** tabs in a plugin's details show what it printed and what it did. They are there for the plugin's author, and they are the first thing an author will ask you for when something goes wrong.

## Update and roll back

When the list has a newer version of an installed plugin, a dot appears on the Library entry and the plugin shows under **Updates** in the sidebar. Press **Update to *version***. The sheet shows what the new version can do, with anything new since your last approval marked, and asks as an install does.

An update that would be able to do more than the version before it does not reach the list right away. It waits for a person to review it, and so does every version of a plugin that opens a window.

Hew keeps the one version you had before the update. **Roll back to *version*** on the plugin's panel brings it back, after showing what that version can do. The two versions trade places: the newer one is now the kept one, and nothing earlier is kept, so the Roll back button goes away.

**Update to *version*** takes you forward again. When the list offers the plugin, the button installs the list's version as any update does. Otherwise it brings back the kept copy, so a plugin installed from a file returns to its newer version without the file. Hew asks first and shows what that version can do.

When rolling back or returning to the kept copy can't work, the button is grayed and says why: that version needs a newer Hew, it needs a plugin you no longer have, one of its command names is now used by another plugin, or the list has blocked it.

## Turn a plugin off

Every installed plugin has an **On / Off** switch on its row. Off, the plugin runs nothing and its menu items, buttons, and windows are gone. Its settings and saved data stay.

If other plugins need the one you turn off, they are turned off with it, and Hew names them. A plugin whose switch is grayed with "Needs *name*" needs another plugin that is missing or off: install or turn on that one first.

Turning a plugin on asks first. Turning one off never does.

## Uninstall

**Uninstall** on a plugin's panel asks "Remove *name* and its settings?" and removes the plugin, its settings, and everything it saved on this device. If other plugins need it, the question names them, and they are turned off when you confirm.

![The uninstall question on a plugin's panel, asking whether to remove Manifest Only and its settings, with Keep it and Uninstall buttons](/docs/plugins-uninstall.webp)

What the plugin wrote into a model, such as a part number on a part, stays in the model file. The data it kept for itself does not travel with a model file and is not part of Undo.

## When the list blocks a plugin

The plugin list can block a version of a plugin, or a whole plugin, that turned out to be harmful. Hew turns a blocked plugin off the next time it checks the list, tells you, and links to the reason under **Why it was blocked**. If a safe version exists, the row offers it.

## Where plugins are kept

In the desktop app, plugins are installed for your user account on this computer. In a browser, they are kept by the browser for this site, in this browser profile; clearing the site's data removes them. A plugin installed in one place is not installed in the other.

## Checking the list

**Check for new and changed items**, in **Settings ▸ Plugins** and **Settings ▸ Folders**, is one setting. On, Hew checks your Library sources when you open the Library, and the plugin list when you open Plugins and, if you have a plugin from the list, when Hew starts. Off, Hew checks only when you press **Refresh**. With it off, updates and blocks reach you only when you refresh. [What Hew fetches](/privacy/network/) says what those requests carry.

A copy of Hew that someone hosts with outside sources turned off can't reach the plugin list at all. It says so, and installs from a file.

## Plugins on your phone

Shop Mode has its own **Plugins** sheet, opened from the settings menu. It installs from the plugin list or from a file, and it turns plugins on and off and removes them, as the Library does.

A plugin can add a list of its own to Shop Mode, such as a cut list. Each one is a row in the document menu, named with the plugin's name beside it.

Shop Mode shows no plugin windows and opens no links for a plugin, and a plugin can't ask for more permissions there. A plugin that tries is told no, and Hew says "*name* cannot open a window in Shop Mode."

## Writing your own

**Developer mode**, in **Settings ▸ Plugins** in the desktop app, runs a plugin straight from the folder you are writing it in. Leave it off unless you write plugins. [Write a plugin](/plugins/write/) has the rest.
