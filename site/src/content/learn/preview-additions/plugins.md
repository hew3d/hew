---
title: "Plugins: passages for other chapters"
description: "Text held back from other chapters until plugins graduate from Preview."
order: 108
preview: [plugins]
---
This page is not published. It holds the text about plugins that belongs in other chapters, kept out of them so that the published guide describes exactly what a production build has. When the feature graduates, move each section into the place it names and delete this page. Each section is the exact text to paste, between the fences.

## Section 1

Chapter **Interface**: a whole section, placed between **Menus and title bar** and **Light and dark**.

~~~markdown
## While a plugin runs

A plugin command changes the model as one undo step, so Hew keeps the model to itself until the command is done. A notice at the top of the window names what is running, for example "Cut List is working…", and its **Cancel** button stops the command. The notice appears the moment the command starts, so a quick command makes it blink.

Until the command finishes, everything that would change the model is grayed: menu items, the command palette, the dock, the tool rail, the panels, and the confirm button of an open dialog. Hover a grayed control to see why: "Waiting for Cut List to finish". The Mac menu bar grays the same items but can't show a reason; the notice in the window is the reason. The cursor over the model turns to a wait cursor. A shortcut for a grayed command, or a click on the model, makes the notice pulse and does nothing else.

You can still look around. Orbit, pan, zoom, the standard views, the command palette, Settings, and Help all work during the run.

Nothing you do during the run is saved up for later, with one exception: a file you open from Finder or your file manager opens when the run ends. If you were partway through drawing or dragging when the run started, that is cancelled, the same as pressing `Esc`. A shape you had already finished can still be retyped afterward, as long as the command left the model unchanged.
~~~

## Section 2

Chapter **Keyboard shortcuts**, section **Commands**: a new paragraph after the table, before the heading **Changing shortcuts**.

~~~markdown
While a plugin command runs, the shortcuts for commands that change the model do nothing except pulse the notice at the top of the window. Navigation, Settings, and the command palette keep their keys. See [While a plugin runs](/learn/interface/#while-a-plugin-runs).
~~~

## Section 3

Chapter **Files, saving, and recovery**, section **Undo history**: add to the end of the first paragraph, after "...not just the bare verb."

~~~markdown
While a plugin command runs, Undo and Redo are grayed; they come back when the command finishes or you cancel it.
~~~

## Section 4

Chapter **The Library**: a new paragraph at the end of the introduction, before the heading **What a library item is**.

~~~markdown
The same window has a second side, **Plugins**, chosen with the switch at the top. It is where you find, install, and manage add-ons made by other people. See [Plugins](/learn/plugins/).
~~~

## Section 5

Chapter **Printing**, section **Each Scene and the cut list**: a new paragraph at the end of the section.

~~~markdown
A plugin can add pages of its own to a print job, such as a parts report. Each set of pages a plugin offers is a checkbox in the print dialog, named with the plugin's name. Check it and the row says "Getting pages…" until the plugin has made them, then how many there are; **Print…** and **Save PDF…** wait until then. Plugin pages come after the cut-list pages and count in "Page N of M". If the plugin can't make its pages, the row says so and the rest of the job prints without them.
~~~

## Section 6

Chapter **Hew on your phone**, section **Working in Shop Mode**: a new paragraph at the end of the section.

~~~markdown
Plugins work in Shop Mode too. **Plugins** in the settings menu installs one from the plugin list or from a file, and a plugin can add a list of its own to the document menu, beside the Parts sheet. A plugin's windows don't open on the phone. See [Plugins on your phone](/learn/plugins/#plugins-on-your-phone).
~~~

## Section 7

Chapter **Settings**: a whole section, placed between **Editing** and **Theme**.

~~~markdown
## Plugins

**Settings ▸ Plugins** shows how many plugins are installed, how many are turned on, and how many have an update. **Manage plugins…** opens the Plugins side of the Library, where everything else about plugins is done.

**Check for new and changed items** is the same setting as the one under **Settings ▸ Folders**. On, Hew checks your Library sources and the plugin list when it starts and when you open the Library. Off, it checks only when you press **Refresh**.

**Developer mode**, in the desktop app, runs a plugin straight from the folder it is being written in. Turn it on only if you write plugins. See [Plugins](/learn/plugins/).
~~~

## Section 8

Chapter **Publishing a source**, section **6. Tell people, or ask to be listed**: a new paragraph at the end of the section.

~~~markdown
A source holds Library items only. Plugins are listed separately, in the Hew plugin list; [Write a plugin](/plugins/write/) says how to get one listed.
~~~
