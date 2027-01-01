---
title: "Organizing your model"
description: "Names, tags, visibility toggles, and the Outliner keep a growing model legible and searchable."
order: 16
---

Once a model outgrows a dozen objects, you stop finding things by orbiting around looking for them. The right-hand tray is the answer: the **Outliner** shows everything, **Object Info** names and tags the selected thing, and **Tags** toggles whole categories on and off.

<docs-video theme="dark" slug="organizing" label="organizing demonstration"></docs-video>

![A named group with a tag: Object Info shows the name and tag chip, the Outliner shows the group row, and the Tags panel shows the tag tree with counts](/docs/organization.webp)

## The Outliner

The Outliner (View ▸ Model Info, `⇧⌘I` / `Ctrl+Shift+I`) lists the document tree under a root **Model** row: every object, group (expandable), component instance, and free-standing sketch.

- **Click** a row to select it, `Shift`/`⌘`/`Ctrl`-click for multi-select.
- **Double-click** a row to enter that item's editing context, exactly like double-clicking it in the viewport. The breadcrumb at the top shows your current context and steps you back out.
- **Drag** a row onto a group to move it in, or onto the Model row to pull it back out to the top level — see [Adding to an existing group](/learn/groups-and-components/#adding-to-an-existing-group).
- **The dot at the row's right edge** toggles visibility: ● shown, ○ hidden. Hiding a group hides everything inside it — a child of a hidden group shows a fainter ○ to say "hidden because its parent is."
- **Filter** the list with the search field above it: type a few letters and only matches (plus the collapsed groups standing between them and the top, shown dimmed) stay visible. Clear it to get everything back, including whatever you'd expanded or collapsed by hand.
- **Sort** the list with the three small buttons next to the search field: **Document order** (the default, the order things were made), **Name**, or **Kind** (objects, groups, components, then sketches, each by name). Names ignore capitals and read numbers as numbers, so "Group 2" comes before "Group 10". The choice applies at every level, is remembered for you rather than saved in the file, and only changes the order you see: an unnamed "Group 3" stays "Group 3".
- **Hide or show everything at once** from the Model row's own eye, or hover a group row for a second, stacked-eye button that hides or shows every one of its members in one click, reaching into nested groups too.
- **Linked copies** show a link icon in place of the hexagon, and a **×N** badge when more than one copy shares the shape. A copy reads as its own name if it has one, else the shared name, else the board's name, else "Copies". Hover the badge to light up the other copies; hover the row for a small **Copies** menu with Unlink, Unlink all, Make component, Select all copies, and Rename. See [Linked copies](/learn/groups-and-components/#linked-copies).
- Icons carry meaning: a cube is an object (a flat panel or curved sheet has a thin outline, and any other open shape has a dashed one), a folder is a group, a hexagon is a component instance, two linked rings are a linked copy, a pen curve is a sketch.

## Hide and unhide

Three commands in the Edit menu hide and show things without a trip to the Outliner.

- **Edit ▸ Hide** hides the selected objects, groups, and components, locked ones included. Lines, guides, and dimensions in the selection stay visible and stay selected. With no object, group, or component selected, Hide is grayed out.
- **Edit ▸ Unhide Last** shows what your most recent hide took, whether that was the Hide command, a dot in the Outliner, or a group's stacked-eye button. It is grayed out once none of those things is still hidden, and it starts empty each time you open a file. Something inside a hidden group, or carrying a hidden tag, stays out of sight until the group or tag shows too.
- **Edit ▸ Unhide All** shows every hidden object, group, and component in the model, whichever group or component you have open. Hidden tags stay hidden; switch those back on in the Tags panel.

None of the three has a key. All are in the command palette, and Settings ▸ Keyboard shortcuts gives them one ([Changing shortcuts](/learn/keyboard-shortcuts/#changing-shortcuts)).

Hiding is not an undo step, so Undo doesn't bring a hidden thing back; Unhide Last does. What's hidden is saved in the file, so hiding or showing anything, a tag included, counts as a change: the document is marked unsaved, and Hew asks about saving before it closes. Hide a part while a component is open and it is hidden in every copy of that component.

To hide everything outside the group or component you are editing, use **View ▸ Hide Rest of Model** ([Viewing your model](/learn/viewing/#controlling-what-you-see)). It hides nothing for good and changes nothing in the file.

## Object Info: names and tags

Object Info (View ▸ Object Info, `⇧⌘O` / `Ctrl+Shift+O`) shows the single selected item:

- **Name**: type a new one and press `Enter`. Clear the field to fall back to the automatic label ("Object 1", "Group 2", …). Sketches can't be renamed. Press `F2` with one thing selected to go straight to this field: the tray and Object Info open if they were closed, and the name is selected so you can type over it. `Esc` abandons the edit and puts the old name back; inside a group or component it does not also step you out. `F2` does nothing with several things selected, or when the selection is locked or has no name to edit.
- **Type**: Object, Group, Component, Linked copy, or Sketch.
- **Copies**, for a linked copy: **Linked copies: N**, a **Select all copies** link, and the **Unlink** and **Make component** buttons. The two name fields read **Name (all copies)**, which renames every copy, and **This copy**, which names only the selected one; leave **This copy** empty and the shared name shows.
- **Geometry**, for objects: **Solid**, **Flat panel**, **Curved sheet**, or what's open ("Open: 2 openings", "Open edges branch"). An object that isn't solid also gets the buttons that apply: **Close**, **Add thickness…**, **Keep as is**, and **Show in list**. [Core concepts](/learn/core-concepts/) explains why solids matter.
- **Dimensions**: the selection's overall size — `X × Y × Z` in your current units — as a world, axis-aligned bounding box. A rotated part's box is bigger than its own footprint, same as SketchUp's; it's the number that tells you whether the thing fits your print bed or stock, not its true local size.
- **Volume**, **Surface area**, and **Size**: under Dimensions, in your current units. Volume and area switch between small and large units as they grow (cm³ and m³, in³ and ft³, and likewise for area). **Size** is the part's length, width, and thickness along its own axes when Hew has them, otherwise the same world box as Dimensions; hover it to see which. A group or component adds up everything inside, hidden members included, and a copy counts once per placement. If any piece isn't closed, Volume shows a dash and **Not closed** (a sum would mean nothing), and Surface area still adds up.
- **Tags**: the item's tag chips. Click **+** to add a tag from a list of the model's tags, or to make a new one ([Tags](#tags) below); click a chip's **×** to remove it. Click a chip's name to jump to that tag in the Tags panel: the panel opens if it was closed, the tag's parents open, and the tag's row is selected and scrolled into view.
- **Materials**: every material on the selection, each as a swatch and a name. It covers the item's own material and any single faces you painted. For a group or a component, it covers everything inside, so you can see at a glance what a whole kitchen is made of. Click one to jump to it in the Materials panel, which opens if it was closed. Nothing here removes a material; use the Paint tool for that. An unpainted selection reads **None**. After twelve materials, **+N more** shows the rest.

With several things selected, Object Info shows the count, the selection's combined Dimensions, the summed **Volume** and **Surface area** (something selected inside another selected group counts once), and a **Tags** section for the whole selection: the tags that *every* selected item carries. **+** adds a tag to every selected item (it appears in the list at once; the list it offers leaves out only the tags every selected item already has) and a chip's **×** removes it from all of them — each as a single undo step. Chips there jump to the Tags panel the same way. A **Materials** list below it shows every material across the whole selection. A tag only some of the selection carries isn't listed; select those items on their own to see it. Select one item to edit its name and other details.

## Tags

Tags are labels for slicing a model into toggleable categories — Structure, Hardware, Reference, whatever fits your project. Unlike groups, tags don't affect the model tree; an object can carry any number of tags no matter where it lives.

- **Add a tag** in Object Info with the **+** button. A list of the model's tags opens under the field, minus the ones the item already has. Type a few letters to narrow it; they match anywhere in a tag's path, capitals ignored. `↓` and `↑` move the highlight, and `Enter` or a click adds the highlighted tag. `Esc` closes the list, and a second `Esc` closes the field without adding anything.
- **Make a new tag** in the same field: type a name no tag has and the last row of the list reads **Create "name"**. Press `Enter` with nothing highlighted, or click that row. Use `/` to nest: typing `Structure/Roof` creates (or reuses) a *Structure* parent with a *Roof* child. Adding a tag that's currently hidden hides the item at once.
- **The Tags panel** (View ▸ Tags, `⇧⌘T` / `Ctrl+Shift+T`) shows the resulting tree, with a count of tagged items on each row and an eye toggle that hides everything tagged at or under that path.
- **Click a tag** to select everything that carries it (or a tag nested under it) — the same gesture as clicking a row in the Outliner, and the quickest way to grab a whole category to move, group, or re-tag it.
- **Rename a tag** the way you rename a file: click the already-selected row a second time (a moment later, not a double-click), or double-click it, or click it and press `F2`, and its name opens for editing in place. Enter commits, Escape cancels, and either way the row keeps the keyboard, so `F2` opens the name again. Only that segment changes — sub-tags and every item carrying the tag follow it, and the rename is undoable. A name that's already in use is refused.
- **Filter tags** with the search field above the list, the same way you filter the Outliner: type a few letters and only matching tags stay, plus the tags that hold them (shown dimmed). Tags are listed alphabetically, ignoring capitals and reading numbers as numbers.
- Tag visibility **composes** with Outliner visibility — an item hidden by either stays hidden until both show it again.
- **Delete a tag** with the **×** button on its row. This removes the tag (and any sub-tags) from every item that carries it — the items themselves are never deleted, and anything that was hidden only by that tag becomes visible again. Deleting a tag is undoable.
- Tags import from SketchUp files, so a tagged SketchUp model arrives pre-organized. They're saved in your `.hew` file and searchable in the command palette.

## Practical conventions

- Name objects as soon as a model has more than a few — future you (and the command palette, which searches model names) will thank you.
- Prefer **groups** for things that move together, **tags** for things that show/hide together, and **components** for repeated parts ([Groups and components](/learn/groups-and-components/)).
- The badge in the status bar tells you *whether* anything isn't solid; the Outliner's icons, Object Info, and **Object ▸ Model Health…** tell you *what*.
