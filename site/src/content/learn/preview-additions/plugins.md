---
title: "Plugins: passages for other chapters"
description: "Text held back from other chapters until plugins graduate from Preview."
order: 108
preview: [plugins]
---
This page is not published. It holds the text that describes what Hew does while a plugin command runs, kept out of the chapters named below so that the published guide describes exactly what a production build has. When the feature graduates, move each section into the place it names and delete this page. Each section is the exact text to paste, between the fences.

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
