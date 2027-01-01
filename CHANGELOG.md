# Changelog

Installers for macOS, Windows, and Linux and the self-hosting tarball
are on each version's [GitHub release page](https://github.com/hew3d/hew/releases).
The same build runs in the browser at [app.hew3d.com](https://app.hew3d.com).

A newer Hew always opens documents saved by an older one. From 1.5.1
on, the reverse holds too: an older Hew opens a file saved by a newer
one, keeps the features it doesn't understand, and writes them back when
you save. Hew 1.5.0 and earlier refuse a file that uses features newer
than they are. A release that stops older versions from opening its
files altogether says so under **Changed**.

## [Unreleased]

### Added

- Plugins. A plugin is an add-on made by someone else. It can add commands, menu items, toolbar buttons, a window of its own, print pages, Shop Mode lists, and import and export formats. Find and install plugins on the new **Plugins** side of the Library window, from the Hew plugin list or from a `.hewplugin` file. Nothing runs until you install one. Plugins work in the browser, in the Mac, Windows, and Linux apps, and in Shop Mode, which shows no plugin windows. The guide has a [Plugins chapter](https://hew3d.com/learn/plugins/).
- Each plugin does only what you allow. The install sheet lists what it will be able to do, and the desktop app asks a second time in a system dialog. An update asks again, and one that can do more than the version before is held for review before the list offers it. **Roll back** returns to the version you had. Each plugin has its own on/off switch.
- A plugin gets no permission for the internet. To send you to a web page it has to ask, and Hew shows the whole address before anything opens. One exception: in Chrome, Edge, and other Chromium browsers, and in the Windows app, a plugin that opens a window can still send out what it is allowed to read, without asking you. Firefox and the Linux app were tested and do not allow it. In Safari and the Mac app a test heard no connection, but it did not check name lookups. Phone browsers have not been tested. The install sheet warns you wherever a plugin's window can do this or the testing is not finished, and on the Hew plugin list a person reads the code of every version that has a window before it is offered. Install a plugin that opens a window only if you trust who made it. The [plugin reference](docs/agents/PLUGINS.md) lists what was measured on each browser engine and what was not.
- A plugin command that changes the model is one step in Undo. While it runs, a notice names the plugin and **Cancel** stops it.
- Plugin screens are translated into German, Arabic, Russian, and Japanese.
- **Settings ▸ Plugins** lists your plugins with a switch to turn each one on or off, and says when updates are waiting. **Manage plugins…** opens the Library for everything else, and in the desktop app **Developer mode** runs a plugin from the folder you are writing it in.
- For plugin authors: [Write a plugin](https://hew3d.com/plugins/write/) covers the manifest, permissions, testing from a folder, and getting listed. The plugin API is 0.x and can change between releases; this changelog will say when it does.
- API and `hew-cli`: 21 commands are new. Five are for working on a plugin in the desktop app: `hew.plugin.list`, `hew.plugin.activity`, `hew.plugin.console`, `hew.plugin.dev`, and `hew.plugin.reload`, with `hew-cli plugin dev <folder> --live` and `hew-cli plugin list --live`. The other sixteen are calls a plugin makes, and any other caller is refused `host_capability_missing`: `hew.ui.open`, `hew.ui.close`, `hew.ui.ask`, `hew.ui.toast`, `hew.ui.open_url`, `hew.ui.window.set`, `hew.ui.window.focus`, `hew.ui.sheet.refresh`, `hew.files.open`, `hew.files.save_target`, `hew.files.write`, `hew.files.view_pdf`, `hew.clipboard.read_text`, `hew.clipboard.write_text`, `hew.i18n.set_locale`, and `hew.permissions.request`. No API command installs, updates, or removes a plugin, and an agent connected through `hew-cli mcp` can call `hew.plugin.list` and none of the other four.
- Hew says when a change reaches linked copies. Renaming, painting, or reshaping one copy can change the others. A message now says so for a rename, for a paint, and for a shape edit that reaches a copy of a different size, the first three times for each. It offers a way back: **Only this one** for a new name, or for a paint that one copy can take alone, and **Undo** otherwise. **Settings ▸ Editing** has a switch for the messages on every platform; turning it back on starts the count again. Changes made through the API or by a plugin show no message.
- Russian interface, translated by YakovBond. (7fe59f6c, 472e9397, [#189], @yakovbond)
- Japanese interface, translated by nonasige（のなしげ）. (0d452a7e, [#203], @nonasige-ui)
- **View ▸ Realistic Materials** draws metallic and polished materials with reflections. They reflect a built-in studio, not the model, so a mirror does not show the objects in front of it. Plain materials and unpainted faces look the same on or off. The setting is kept for the app on this computer and every window follows it. It starts on where the graphics card draws the view and off under software rendering. Shop Mode, the Library's View in 3D and As shown prints show the reflections too, and `<hew-viewer>` shows them wherever the browser draws with the graphics card.
- The Materials panel has a **Presets** row: Mirror, Glass, Water, Polished metal, and Matte. One click sets the selected material's opacity, metallic, and roughness, as one undo step.
- GLB and USDZ export write a material's metallic and roughness, and importing a glTF or GLB file reads them. A Mirror or Glass material survives a GLB export and import.
- `<hew-viewer>` shows SketchUp files. A `.skp` from SketchUp 3 through SketchUp 2027 appears with its materials, textures, groups, and components, read by the importer Hew itself uses. A large file shows a percentage while it loads. Two new files in the bundle, `hew-viewer-skp.js` and `hew-viewer-skp.wasm`, hold the importer; a page that shows only `.hew` files never downloads them.
- `<hew-viewer>` takes a file the page already holds: `element.load(file)` accepts a `File`, a `Blob`, an `ArrayBuffer`, or a typed array and resolves to the outcome. The element has a `state` property and fires a `hew-viewer-state` event when the state changes. The file is read in the visitor's browser and uploaded nowhere.
- Web: the protocol for a website to hand one `.skp` or `.hew` file to Hew in a new tab, behind an "Open this file?" question. Hew accepts files only from the sites on a list built into it. This release accepts only `https://skpwright.com`; adding a site takes a release. `docs/dev/SITE_HANDOFF.md` describes it.
- Save PDF writes Polish, Czech, Turkish, Greek, Cyrillic, and Arabic text as itself, and the text can be selected and searched. Every character outside Western European used to print as `?`. A fraction such as ⅜ prints as one character. Text the bundled fonts do not cover, such as Japanese, Hebrew, Chinese, Korean, and Thai, and some symbols, is drawn as a picture that matches the preview and cannot be selected.
- Save PDF in the Mac, Windows, and Linux apps writes Japanese as text that can be selected and searched, in regular and bold. Hew takes it from a Japanese font already on the computer: Hiragino Sans on a Mac, Yu Gothic on Windows, Noto Sans CJK JP on Linux, each with a short list of fallbacks. Nothing is downloaded, and only the characters used go into the file. Without a usable Japanese font, and in the browser, Japanese is still drawn as a picture. Chinese text prints in the same font, with Japanese character forms.
- Save As and Export write a SketchUp file for the exact version you pick, 2021 through 2027 included. Those seven used to be one choice, "SketchUp 2021 and later".
- API and `hew-cli`: `hew.doc.save` and `hew.doc.export` take the formats `skp2021` to `skp2027`, beside `skp2013` to `skp2020` and `skp3` to `skp8`. `hew.doc.export` returns `simplified` and `writer_notes`, as `hew.doc.save` does.
- API and `hew-cli`: `hew.print.pdf` embeds the same fonts. Text that no font covers prints as empty boxes, and the result names it in a new `warnings` field: `[{"code": "pdf_text_not_drawn", "strings": […]}]`. `hew-cli dispatch` also prints one line on stderr.
- API and `hew-cli`: `hew.print.pdf` draws Japanese text from the same installed fonts, where it used to print empty boxes. On a machine with no usable Japanese font it still prints boxes and names the text under `warnings`.
- **Settings ▸ Units ▸ Decimal mark**: Automatic, Period, or Comma. With Comma, Hew writes numbers with a comma, `2,5 m`, in the Measurements box, Object Info, dimensions, and print labels, and a typed list takes a semicolon: a 3 by 4 rectangle is `3;4`. Automatic follows Hew's language, not the computer's region: German and Russian give Comma, and English, Arabic, and Japanese give Period. The setting is kept on each computer. Plugins keep writing numbers the way Hew's language does.
- A Scale corner grip takes three typed values, `1,2,3`, for x, y, and z. One value still scales all three together. ([#137])
- A semicolon separates the values of a typed list with either decimal mark: `3;4` in Rectangle, `2;3` on a Scale edge grip, `4x;3x` for a grid of copies.
- The decimal key on a numeric keypad types a decimal mark in the Measurements box on every keyboard layout.
- Orbit goes over the top. It no longer stops at straight up or straight down: keep dragging and the model turns upside down, as in SketchUp, and comes upright again if you carry on. A Scene or a file saved from an upside-down view comes back that way. A click on the view die or the Home view, a standard view, or the first movement in Fly, Walk, Look Around, or Position Camera puts the model upright. The web viewer and the Library preview show every view upright. ([#101])
- **Trackpad navigation** in Settings ▸ View, off by default. A two-finger scroll orbits, Shift plus scroll pans, and Ctrl plus scroll zooms toward the cursor, all without interrupting the tool in use. A mouse wheel orbits too while it is on. A pinch zooms in Chrome, Edge, and Firefox; the Mac app and Safari do not zoom on a pinch. Walk, Look Around, Position Camera, and Fly are unchanged.
- **Pan with the right mouse button** in Settings ▸ View, off by default. On, a right-button drag pans and Shift makes it orbit, and Fly starts from Camera ▸ Fly or the command palette. A right hold still flies in Walk, Look Around, and Position Camera, and when pressed during a left-button drag. ([#190], [#195], @tdallison)
- Move picks up a drawn corner: with nothing selected, click an endpoint of a drawing and the lines meeting there follow. (@mumpelmat)
- Snap parallel to a reference edge: rest the cursor on an edge for a second during a move, a rotation, or a shape, and snap along it. The drawing tools also snap square to it. (@mumpelmat)
- Settings has a search box on Windows, on Linux, and in the browser. It finds a setting by its name, its description, or one of its choices, and a shortcut command by its name or its keys, then opens the page and highlights what you picked. `Ctrl+F` or `Ctrl+E` puts the cursor in it.
- Settings works from the keyboard on Windows, on Linux, and in the browser. `Tab` moves between the back arrow, the search box, the list of pages, and the settings, and `F6` hops between those areas. The arrow keys move through the list of pages, search results, and shortcut commands. `Alt+←` goes back one level.
- Mac: `←` and `→` move between the tabs of the Settings window, and the arrow keys move through the shortcut categories and commands.
- A setting you have changed shows a reset button beside it. Settings with no single default have none: Measurement system, Length format, the Library folder, the server, and automatic updates.
- **Settings ▸ Units** shows three sample lengths under **How lengths read**. They change as you change the format and the precision.
- **Settings ▸ General** has **Show the welcome screen at startup**, on every platform. It is the same setting as **Show on startup** on the welcome screen.
- Windows and Linux: **Settings ▸ General** shows the version you have, with a **Check for updates** button.
- Settings has an **About Hew** page on Windows, on Linux, and in the browser, with the version and buttons for Hew Help, the release notes, the website, Report Bug, and Sent Reports.
- Mac: **Hew ▸ About Hew** opens a Hew window with the icon, the version, and the same five buttons. Report Bug and Sent Reports open in the Hew window and leave About Hew open. A number beside Sent Reports counts the reports with news, as the Help menu does. The window replaces the system About panel.
- **View ▸ Hide Rest of Model** hides what is outside the group or component you are editing, where it used to dim. The objects, groups, and components outside, the other copies of an open component included, are not drawn and can't be clicked or snapped to. Lines and shapes drawn outside stay dimmed, and guides, dimensions, and text are unchanged. Something you select from the Outliner while editing shows dimmed. The setting is kept for the app on this computer, every window follows it, and it starts off. Prints show the whole model, and Scenes and saved files don't record it. ([#92])
- **Edit ▸ Hide**, **Unhide Last**, and **Unhide All**. Hide hides the selected objects, groups, and components. Unhide Last shows what the most recent hide took, from the command or from the Outliner, and is forgotten when a file is opened. Unhide All shows every hidden object, group, and component in the model and leaves hidden tags alone. None has a key by default; give them one in **Settings ▸ Keyboard shortcuts**. Each is grayed out when it would do nothing. ([#185])
- `F2` renames. With one thing selected it goes to the name field in Object Info, opening the tray if it was closed, and selects the name; for a component that is Definition Name. With a row focused in the Scenes, Components, Tags, or Materials panel it renames that row in place. The command is named Rename in the command palette and in **Settings ▸ Keyboard shortcuts**, where its key can be changed. ([#155])
- Tag and Material rows take keyboard focus: `Tab` reaches them, and `Enter` or `Space` selects as a click does.
- The add-tag field in Object Info lists the model's tags. Typing narrows the list, `↓` and `↑` move through it, and `Enter` or a click adds the highlighted tag. A name no tag has gets a **Create** row at the end. Picking a tag whose name contains a `/` adds that tag and no longer makes a nested one.
- 3D mouse support in the Linux and Windows apps: a 3Dconnexion SpaceMouse, or a device compatible with it, orbits, pans, and zooms in one motion while the other hand draws. **Settings ▸ 3D Mouse** locks the horizon, turns off, reverses, or tunes each axis, and gives each device button a command. On Linux it needs [spacenavd](https://github.com/FreeSpacenav/spacenavd); version 1.0 or later also stops the view when the device is unplugged. On Windows nothing needs installing, and the 3Dconnexion driver can stay installed. The Mac app and the browser do not read the device yet. ([#73], @DaveMDS)

### Changed

- **Smooth camera moves** in Settings ▸ View is now two settings. **Coast after a drag** is off by default, so orbit and pan stop when you let go; turn it on to get the glide back. **Animate view changes** is on by default and covers the view die, the Home view, and Scenes. If you had turned Smooth camera moves off, both start off; if you had turned it off and back on, coasting stays on. Animate view changes is the one that wins over Scene Transitions. Shop Mode follows both, so an orbit on a phone stops when your finger lifts.
- From a Top or Bottom view, a small orbit drag can cross over the top where it used to stop.
- A second click on the view die, or the Home view, partway through a turn starts from where the view is. It used to snap level first.
- With Realistic Materials on, a SketchUp or glTF file whose materials state metallic and roughness draws with reflections where it drew with a highlight before. Turn the setting off in the View menu to get the earlier look.
- A GLB export of a material with metallic or roughness set writes those values. Every material used to export as metallic 0 and roughness 0.8, and plain materials still do. A material that carries a metallic or roughness map exports its values without the map, usually 1 and 1, so another viewer draws it fully metallic.
- A GLB export of a see-through material writes `"alphaMode": "BLEND"`, so other viewers draw it see-through. They used to draw it opaque. A model with only opaque plain materials exports the same file as before.
- Importing a glTF or GLB file merges two materials only when their metallic and roughness match as well as their color and texture.
- The `<hew-viewer>` bundle is nine files, up from seven. Replace the whole `hew-viewer` folder on your site when you update, and keep the files together.
- `<hew-viewer>` says "This isn't a Hew or SketchUp file." for a file it can't identify. It used to say "This isn't a Hew file."
- Save As and Export have one **SketchUp (.skp)** entry with a **Version** list: SketchUp 2027 down to 2013, then 8 down to 3. It replaces "SketchUp 2021 and later (.skp)", the "Older SketchUp versions" group, and the checkbox "Avoid features older SketchUp versions cannot open". The list starts on the version of the file you opened, and on SketchUp 2027 for a document that did not come from a `.skp`.
- A file from SketchUp 2021 to 2027 saves back as its own version. Save used to write every one of them as a SketchUp 2026 or 2027 file.
- A version that cannot hold something in the model leaves it out, and the save notice lists it. SketchUp 2021 to 2024 leave out the metallic, roughness, and map data of physically based materials, and SketchUp 2021 writes nested tags as flat tags named by their path.
- Notes about what a SketchUp save left out name the version the way SketchUp does, as "SketchUp 2014". Some used to give an internal number in place of the year.
- API and `hew-cli`: `compat` on `hew.doc.save` and `hew.doc.export` is deprecated. With `skp` it writes `skp2026`; with `skp2021` to `skp2027` it does nothing; with any other format it is refused, as before. Name the version instead.
- A saved PDF with any text outside Western European is set in Noto Sans instead of Helvetica, and its text runs 5 to 10% wider. A PDF with only Western European text is the same file as before. Print…, which goes through the system print dialog, is unchanged.
- Save PDF in the Print dialog opens its save panel in the folder of the document's file. It used to open in the folder the last file panel had used. For a document that has never been saved, the desktop app opens where it did before, and the browser opens where the last PDF from the Print dialog was saved.
- The date on a printed page follows Hew's language. English Hew on a Japanese system used to print a Japanese date. Your region's date format is kept when it shares Hew's language, so British English still prints the day first.
- Lines and shapes drawn in a component count toward the limit of one million placed parts, as solids always have. Placing, copying, or pasting a component that holds drawings is refused at that limit with the message Move and Paste already use. A file whose drawings take it past the limit no longer opens.
- A file over that limit, or one that nests components more than 64 levels deep, says so when you open it. Both used to say "This file is damaged and can't be opened." In the Library, View in 3D shows "This model is too large to show here."
- API and `hew-cli`: loading such a file fails with `too_many_placements` or `nesting_too_deep`. Both used to fail with `malformed_manifest`.
- A flat face drawn at an angle, with several points in a straight line along its outline, can be divided into different triangles than before. It looks the same. An STL or glTF export of it can list different triangles.
- A rectangle size typed in the Measurements box reads as the live size does: after the comma or `x`, it shows `4.3 m × ` and the next digits follow the `×`. (@mumpelmat)
- Move on selected lines stretches the lines meeting them instead of detaching them, so a shape stays joined. (@mumpelmat)
- Rotating a selected line keeps its length and stretches the lines meeting it, so a closed shape stays closed. Scale, Flip and copies still take the line alone. (@mumpelmat)
- Textures stand upright on walls. Rows of bricks run level and boards stand on end, as in SketchUp. On floors the top of the picture points along the green axis. Solids with a texture in an existing file keep the look they have, and change once you repaint them completely. (@mumpelmat)
- A texture moves with its solid. Move, Rotate, and Flip carry the pattern along, where it used to stay in place and slide over the solid. Scale keeps the tiles at their real size. (@mumpelmat)
- A file saved with a solid textured this way needs Hew 1.5.1 or later to open. Hew 1.5.1 and 1.5.2 draw those textures the old way and keep the new data when they save. (@mumpelmat)
- The setting that checks Library sources is named **Check for new and changed items** everywhere it appears, and it also covers the plugin list. The stored setting did not change, so your choice carries over.
- Windows: Settings has an **Editing** section with **Copies are linked**. It was missing there.
- Settings on Windows, on Linux, and in the browser is a page that fills the window. The pages are listed down the left side: General, Units, View, Editing, Keyboard shortcuts, Appearance, Library, Plugins, Server, Advanced, and About Hew. It replaces the single long column on Windows, the separate window on Linux, and the small dialog in the browser. The back arrow or `Esc` returns to the model, and so does the browser's Back button. A change still applies the moment you make it, and there is no Save or Apply button.
- Mac: the Settings window keeps its tabs, renamed and regrouped to match those pages. Controls is now **Keyboard shortcuts**, Theme is **Appearance**, and Folders is **Library**. Language moved to **General**, Debug Mode to **Advanced**, the server to a **Server** tab of its own, and **Automatically download and install updates** from Advanced to **General**.
- Mac: each tab of the Settings window shows its settings as the page on the other platforms does. The window's height follows the open tab, growing and shrinking from its bottom edge, and it scrolls where a tab needs more room than the Hew window leaves under it. It can no longer be resized by hand.
- **Settings ▸ Keyboard shortcuts** sorts the commands into nine categories: Draw, Modify, Inspect, Camera, File, Edit, View, Window, and Help. Each category opens a list of its own and shows how many of its commands you have changed. The search box above them lists matching commands from every category. **Reset all shortcuts** asks before it puts every key back. In the Mac app, an open category has a **Back** button above its commands.
- While Settings is open on Windows, on Linux, or in the browser, tool keys and command shortcuts do nothing to the model. Command Palette, Close Window, and Settings keep their shortcuts, and a command chosen from the palette closes Settings before it runs. A file dropped on the window closes Settings and opens.
- **Check for new and changed items** is in **Settings ▸ Library** only. On the Mac it used to be on the Plugins tab as well.
- Messages that point to a setting name its new place: **Settings ▸ Server** for the Open on Phone server and **Settings ▸ Library** for the Library folder and the plugin list check.
- A typed value Hew can't read turns red in the Measurements box while you type it, with "Can't read “1.2.3”." under it, and `Enter` does nothing. The message that appeared after `Enter` is gone. An unfinished entry, such as `3,` in Rectangle, turns red when you press `Enter`. Field of view and eye height entries do the same.
- A number typed with two marks, such as `1,000.5` or `1,000,000`, is red. Hew does not read thousands separators. Where the tool takes a list, the text is read as that list: `1,000.5` in Rectangle is still 1 by 0.5.
- A typed chamfer of `2,5,30deg` is red. It was read as 2.5 at 30°; type `2.5,30deg`.
- The two texture size fields read a bare number in the display unit, and start at 1 m written in that unit. A bare number used to be meters.
- A Scene's seconds field reads `2,5`, and no longer reads `1e3`. Text it can't read stays in the field in red; it used to be replaced by the old value. The Soften degrees field turns red the same way, with no message.

### Fixed

- Slice cuts a component that has only one copy. It showed a blue plane and then answered the click with a message. Where a cut cannot happen, such as on a locked part, the plane is now red before the click.
- A solid or group that was turned after Copy pastes the way it was copied, as a component does. Where Hew cannot tell how it was turned, it pastes an independent copy and says so.
- A click on a Taper or Twist grip drawn over the box takes that grip, not the face behind it.
- From a view that looks straight down a section cut, moving the pointer no longer moves the cut.
- Undo and Redo leave a Protractor gesture running when what it was measuring from did not change.
- A Library thumbnail shows glass and other see-through materials as see-through.
- Line drawings exported or printed from the current camera no longer write an edge twice.
- After an attach, new, or open request gets no answer, `hew-cli mcp --live` refuses the next request that names no document, instead of running it on whichever one is attached.
- The Push/Pull hints name the Command key on a Mac.
- A length typed while `Shift` holds a direction is entered. The number row, decimal point, and minus used to arrive as shifted characters, such as `@` for 2, and nothing happened. The fraction slash, the foot mark from the US quote key, and the French comma are read too.
- `Shift` holds the direction shown toward whatever the cursor has snapped to (a point, edge, guide, or tangent) instead of jumping to the nearest axis. Rectangle, Circle, Polygon, and Arc hold it too, and Rotate and Protractor hold the angle.
- Importing a glTF or GLB file keeps its colors. They came in much darker than the file said, including from a GLB Hew had exported itself. A model already saved with the darker colors keeps them; import the file again to get the right ones.
- A Save pressed while a file was still loading, or just as its name appeared, no longer writes the new document over the file that was open before it. The same holds for `hew.doc.save` with no path sent right after an open. Affects 1.5.2 and earlier.
- A file with a very large face no longer freezes the window for over a minute on Open. A face with a 100,000-point outline and a 100,000-point hole opens in seconds. Faces with thousands of holes open faster too.
- A file whose nested components repeat a drawing hundreds of thousands of times no longer freezes Hew on Open. Hew builds a component's drawing once and draws it for every copy.
- Lines drawn in a component show in a flipped copy of it. A copy made with Flip Along used to show its fills and no lines.
- A face with three holes that meet at a corner and share edges, each hole with its own copy of the shared points, no longer gets a triangle drawn over one of the holes. Other layouts of holes that share edges can still be drawn wrong.
- A value typed too late to redo a shape shows in red in the Measurements box, with the reason under it, such as "Push/Pull already finished. Click to start again." It used to be thrown away after `Enter` with "Dimension entry ended". The value in the box now goes away at the moment another change to the model, an undo included, ends the retype, so the box no longer offers a number that cannot apply. This covers the drawing tools, Push/Pull, Offset, Move, Rotate, Scale, Follow Me, Tape Measure, and Protractor. An array typed too late after a Move or Rotate copy reads "The copies are already placed. Click to start again."
- A typed `0` in Push/Pull and Offset turns red with "Type a distance other than 0." when you press `Enter` or pause for half a second, and nothing is committed. It used to be refused after `Enter` with "Move more before committing". Keep typing, `0.5` for example, and the red clears.
- A number typed while the active tool has nothing to apply it to shows in red with a reason such as "Select has no value to type right now." The digits used to be ignored or to switch tools one key at a time. A single `1` to `6` with nothing typed still switches tools.
- Position Texture ends its session when the model changes under it, for example by an undo. The pins go away and a note beside the cursor reads "Position Texture ended because the model changed. Click the face to start again." The pins used to stay on screen until you next moved the mouse, clicked, or typed.
- Drawing a shape exactly over an identical one adds a second, separate shape with its own row in the outliner. The draw used to do nothing and say nothing. Paste In Place over the original does the same and no longer shows "Already here". With the Line tool the second shape appears when the chain ends, and only when every line in the chain went over an existing one.
- A tag nested under a hidden tag is written hidden in a file saved as SketchUp 2021 or older, where Hew writes tags flat, and a scene that hides a tag hides the tags nested under it. Both used to come out visible in SketchUp.
- Russian: the page count in the print dialog keeps its columns × rows for every number of pages. (@mumpelmat)
- Large models need less memory to open. A model of 34,500 objects and 3 million faces, which failed to open in the web app, now opens. (@mumpelmat)
- The Outliner lists a model with many drawn lines quickly, and an edit lists only what it changed. (@mumpelmat)
- Snapping stays quick in crowded models. A ray through thousands of objects could take seconds to answer, and turning the view waited for it. (@mumpelmat)
- Large models draw and edit much faster. From 2,000 objects on, objects that look alike are drawn together, and Undo, Redo, and Delete rebuild only what changed. In a model of 10,000 objects, an edit took over three minutes and now takes seconds. (@mumpelmat)
- Union, Subtract, and Intersect work on solids whose faces are a hair off flush. Two solids whose touching faces are tilted from each other by less than anyone could see or measure, which can happen after rotating one of them, used to be refused after the click. Slice and a Push/Pull through another solid work on them too. Imported solids and faces beside a rounded edge are unchanged.
- Safari, private window: the Library works. It keeps its files in memory until the page closes, so nothing saved to it there outlasts the window.
- Windows: Settings has **Precision** under Units and the **View** page with its five settings. Both were missing there.
- Windows: with Settings open, `Ctrl+Z`, `Ctrl+V`, `Ctrl+S`, and other command shortcuts no longer change the model behind it.
- Windows: the question about unsaved changes, the command palette, and toasts appear in front of Settings. They used to open behind it.
- The Tape Measure reading in the Measurements box follows a change of units or precision. It used to keep the old format until the next measurement.
- **Show on startup** on the welcome screen and the setting behind it stay in step in every open window.
- Mac: **Help ▸ Hew Help**, **Report Bug**, **Sent Reports**, and **Debug Log** work while the Settings, About Hew, Library, or update window is in front. They used to do nothing there. Report Bug, Sent Reports, and Debug Log bring the Hew window forward first. **File ▸ Open Recent ▸ Clear Recent** works there too.
- Hiding or showing something marks the document unsaved. Hiding an object or a tag and then closing used to lose the change without a prompt, though both are saved in the file. The same holds for a hide made through the API. Applying a Scene still leaves the document as it was.
- `Esc` in a name field in Object Info abandons the edit and keeps the old name. Inside a group or component it used to step out of it as well.
- `Esc` closes an open dialog, such as Print, while you are editing inside a group or component. It used to step out of the group and leave the dialog open.

## [1.5.2] (2026-12-05) - The "Safe Keeping" Release

Every change in this release is a fix, and the largest group is about work that could be lost: a save that replaced a SketchUp file with the part of it Hew had managed to read, a recovery copy that was deleted before it had loaded, and several edits inside an open component or group that saved a file Hew could not open again. If you open SketchUp files in Hew or rely on crash recovery, update.

The file format does not change. 1.5.2 opens and saves the same files as 1.5.1.

### Fixed

#### Saving and files

- Hew no longer saves over a SketchUp file it could not read whole. A `.skp` that was cut short or damaged but still partly readable used to open as the document's own file, and the next Save replaced the whole file with the part that was read, without asking. It now opens as a document with no file of its own: the open report says Hew couldn't read all of it and won't save over the original, and Save asks where to put the document. A file of which nothing can be read is refused instead of opening empty. Affects 1.2.0 through 1.5.1. (9084b1e8)
- Union, Subtract, or Intersect inside an open component or group no longer loses a result that comes out in two or more pieces. Closing the component deleted it and every copy of it, a save made while it was open wrote the file without them, and in a group the pieces moved out of the group. (9084b1e8)
- Ungroup inside an open component no longer leaves a file, or an autosave, that will not reopen. Inside an open group, the released parts no longer end up outside it. (be258ebb, 9084b1e8, [#140], found by @DaveMDS)
- Duplicating a group that holds lines inside an open component, then saving, no longer writes a file that will not reopen. (9084b1e8)
- Push/Pull on a face whose outlines meet at a corner could build a shape that saved but would not reopen. Hew now refuses that pull. (be258ebb)
- Revert to Saved, followed at once by File ▸ New, could load the old file over the new document. (588e4f04)
- Save, Save As, and autosave wait until a large `.skp` that is still opening has finished. (cf3be0a4)
- Locking a linked copy could leave a lock that Unlock did not remove, and the file reopened with every copy locked. (be258ebb)
- Undo and Redo put back exactly what a step changed. A line drawn inside an open component came back offset after Undo and Redo, and undoing Update from Library, Make Unique, Explode, or Unlink could bring back parts the file no longer saved. (be258ebb)
- A component emptied while it was open no longer stays in the model as an invisible, empty component. (be258ebb)

#### Crash recovery

- Recover keeps the autosaved copy until it has loaded. It used to remove the copy first, so one that would not load was gone. A copy that fails now says so, stays stored, and is offered again at the next launch; in the browser Hew goes on to the next copy. (9084b1e8)
- A window changes only the recovery copy it wrote. Starting Hew by opening a file, or drawing in one window while another copy was still waiting, could overwrite or delete a copy you had not recovered yet. (9084b1e8)
- A failed autosave says so. In the browser, an autosave that could not be stored, for example when storage was full, failed without a word, and a later Recover could bring back an older document. A warning now stays up until a copy is stored or nothing is unsaved, and Hew retries every 12 seconds, on the desktop too. (9084b1e8)
- Reloading a browser tab with unsaved work offers that work back. It was never offered, and the reloaded tab could overwrite it. (9084b1e8)

#### Drawing and modeling

- Copying a group's lines out of their plane, or moving some of them out of it, keeps the new lines in the group. They used to land outside it and no longer hid or deleted with it. The same holds for a component's lines. (9084b1e8)
- Resizing an open group with the Tape Measure resizes its lines along with its solids. Only lines drawn since the group was opened used to resize. (9084b1e8)
- Moving or copying a drawing that shares an exact circle with another could bend the other shape and drop the moved lines. (9084b1e8)
- Copying a drawn shape inside an open component out of its plane did nothing and said nothing. (9084b1e8)
- Paste In Place and Paste independent place copied lines and shapes when there is nothing else on the clipboard. (9084b1e8)
- Pulling the end of a cylinder no longer leaves flat patches with hard edges on its wall. (9084b1e8, [#93])
- Follow Me around the rim of a cylinder no longer leaves two hard lines across the flat rings it makes. (9084b1e8)
- A face swept along a path no longer picks up a circle drawn on a neighboring face, which made later operations on it fail. (be258ebb)
- The face highlight comes back when you leave a solid's editing context without moving the mouse. (9084b1e8)

#### Typed values

- An entry Hew can't read is refused, and nothing changes. The Measurements box used to drop the characters it didn't know and act on what was left: `2,5` drew 25 m, `3yd` drew 3 m, `48s` on a circle gave it a 48 m radius, and `-3,5` on a rectangle lost its sign. The entry stays in the box so you can correct it. (9084b1e8)
- The Protractor takes a typed angle exactly. Typing 89 used to give 90, because a typed angle within 2° of an axis snapped to it. (9084b1e8)
- Scale takes two typed values on an edge grip, one for each axis it drives, separated by a comma: `24cm,24cm` or `2,3`. The comma used to be dropped, so `2,3` scaled by 23. A list on a face or corner grip is refused with the reason. (9084b1e8, [#137])
- The texture size fields accept units, such as `600mm` or `2'`. A bare number is still meters. (9084b1e8)

#### Opening and importing

- A SketchUp file without scenes opens the way it was saved: with its saved view, its active section cut, and its axes hidden if the file hides them. (9084b1e8)
- An STL with very long runs of connected triangles no longer crashes the app on import. (9084b1e8)
- An imported shallow dome or fan with a flat rim keeps its shape. It used to be flattened without a warning. (9084b1e8, [#88])
- Importing no longer leaves a seam open where several points fall close together along it. (9084b1e8, [#88])
- A glTF, COLLADA, or SketchUp import names any mesh that came to nothing after cleanup in its report. Such a mesh used to be left out silently. (9084b1e8, [#88])

#### View and interface

- Orbiting a large model, or a view saved far from it, no longer makes the camera leap toward the model. (9084b1e8, [#101])
- Messages from one document are cleared when another opens. (9084b1e8)
- Object Info names a drawn Circle, Arc, Polygon, or Line as the Outliner does. It used to call them all "Curve". (9084b1e8)
- The Fly key legend stays on one line of the status bar. (9084b1e8)
- Edit ▸ Select None works while the Outliner's filter has focus. (9084b1e8)
- A click in Model Health is no longer lost when the "Link identical copies" notice arrives; the notice now sits below the report. (9084b1e8)

#### `hew-cli` and the API

- A client that connects while Hew is still starting gets its answer as soon as Hew is ready. It used to wait 60 seconds and then fail, and `hew-cli mcp --live` could answer `initialize` and then fail every tool call. `--launch` waits up to 30 seconds for the app to appear and gives up, with the reason, after 90. (9084b1e8, [#64])
- `hew-cli` save with no path refuses, and says why, for a `.skp` that was read only in part. `dispatch --file` leaves such a file as it was. (9084b1e8)
- `hew.selection.get` returns the current selection right after `hew.view.enter`, `hew.view.exit`, or a click. (cf3be0a4)
- A window that is still opening a `.skp` refuses save, revert, and close with `document_busy`, so a client can tell a moment to retry from a failed write. (cf3be0a4)
- A `hew.doc.transact` made only of reads no longer rebuilds the window's view. (cf3be0a4)
- `hew-cli` carries on when its output is closed early, as by `| head`, and exits with the status it would have had. (cf3be0a4)

### Changed

- A selected line moves on its own. Move, Rotate, Scale, Flip, Copy, and Cut used to take the whole connected shape when one of its lines was selected; the line now detaches at its ends, and several selected lines move together. To move the whole shape, click inside it or triple-click a line. Inside an open component, lifting single lines out of their plane is refused, with the reason, in a model that uses tags. (9084b1e8)
- When a SketchUp file runs Hew out of memory, the screen names `hew-cli`, which comes with the desktop app and is not held to the app's 4 GB limit, and shows the command that converts that file to `.hew`. (9084b1e8)
- Recovery copies wait until you decide. If you start Hew by opening a file, an earlier copy is kept and offered at the next launch that starts without one. (9084b1e8)

### Security

- The bug-report service gives the same answer for an unknown report id and a wrong token, and records a report as read only when its page is opened from the service's own site. (9084b1e8)

### Development

- The document and session fuzzers cover more operations and check more after each step; they found most of the kernel fixes above. (e20a4854)
- The validator rejects two edges that join the same two vertices (`EdgesShareEndpoints`), and `HEW_FILE_FORMAT.md` lists that among the reader's checks. The set of files that load does not change. (be258ebb)
- The release gate compares against v1.5.1. (1ffd682d)
- The viewer's size budget rises to 750 KB gzipped, a yanked crate is replaced, and the Workers move to a `ws` release without a denial-of-service advisory. (fe36cfbc, 3820406c)
- The message-catalog check runs where `shasum` is missing, and several timing-sensitive tests no longer depend on machine load. (9084b1e8, cf3be0a4)

## [1.5.1] (2026-12-02) - The "Looking Ahead" Release

Hew now opens files saved by a newer Hew. Until this release, a file from a newer version was refused outright. From 1.5.1 on, an older Hew shows what it understands, keeps what it doesn't, and writes that back when you save, so a file can go back and forth between two versions without losing anything along the way.

No feature uses this yet. 1.5.1 saves the same files 1.5.0 does, and 1.5.0 opens them. It matters when the next feature arrives: people on 1.5.1 will still open the files that use it.

### Added

- A file saved by a newer Hew opens. A notice says it has features from a newer Hew, and what this version doesn't understand is kept as it is when you save. (8106d77c)
- Changing an item that holds newer features warns once. Saving then removes those features from the items you changed and from nothing else; Undo back to where you started keeps them. (8106d77c)
- Items this version can't safely change open read-only, labeled with the Hew version they need in the Outliner and Object Info. They can be hidden, copied, and deleted, and a copy is an ordinary part you can edit. (8106d77c)
- A file this version can't read at all says which one can: "This file needs Hew 1.6.0 or later. Update Hew and try again." It used to be reported as damaged in some cases. (8106d77c)
- When a file holds newer data that no longer matches the model, Hew asks whether to keep it or clean it up. (8106d77c)
- API and `hew-cli`: `hew.query.scene` reports a document's newer features as `newer_data`, each node reports whether it is read-only and why, and a write to a read-only node is refused with the code `NewerNode`. (8106d77c)

### Changed

- The `.hew` format gains container 34, used only by files that hold features newer than the baseline. A file with nothing new is saved exactly as 1.5.0 saves it, at manifest 33 and geometry 11, and 1.5.0 opens it. Hew 1.5.0 and earlier cannot open a container-34 file. (8106d77c)
- Saving as `.skp` and every export leave out features this version doesn't understand. (8106d77c)
- The Library's 3D view, Shop Mode, and `<hew-viewer>` show a file from a newer Hew without a notice. (8106d77c)

### Fixed

- Orbit turns about the vertical again after a plan view. After a Scene that looks straight down, a level drag made the model climb and swing, and only a restart put it right. (a9f433b7)

### Development

- The file format grows by named features, each declared in the file with a rule for builds that don't know it; `HEW_FILE_FORMAT.md` has the spec and `DEVELOPMENT.md` rule 8 the procedure for a format change. (8106d77c)
- A release gate builds the previous release's kernel and checks on every verify run that it still reads the files `main` writes, or refuses them on purpose. (8106d77c)
- A debug-only lock check no longer fails on a delete that unlinks the last copy of a linked set. (8106d77c)
- Rust moves to 1.100.1, and cargo, npm, and CI action dependencies are brought up to date. (ceef60e2, f0d71068, f4e1c559, 71ed6bbc, 71730d72)

## [1.5.0] (2026-11-29) - The "Closing the Loop" Release

Lines that close a loop on any plane become a face (just like SketchUp), and faces that enclose a space become a solid (like Hew). Draw a solid cube with twelve Lines and add a roof with just a few more Lines. Flip, Lock, an Eraser, grid arrays in Move, and Union, Subtract, and Intersect across any number of solids fill out the toolset, and copies of an Object are now linked, so editing one changes them all.

Libraries may now be shared. Hew lists items other people publish on GitHub, GitLab, Codeberg, or any website, and follows them for updates. View in 3D turns an item around before you insert it, Edit changes an item in place, and Hew tells you when the Library holds a newer version of a part in your model. The same 3D view ships as `<hew-viewer>`, one tag that shows a `.hew` model on your own website.

A view die (viewcube) in the corner replaces the standard-view chips, and the "pips" underneath show which plane is in play. Locking to a plane is more intuitive, following the angle of the camera. Set your own keyboard shortcuts for any Hew command. Under it all are many more fixes to SketchUp file reading, saving, modeling, and much, much more.

Hew is no longer English-only - the interface is now translated into German and Arabic (properly RTL, even).

Five outside contributors wrote a large share of this release: the shortcuts, both translations, mixed selection, and most of the Save and security fixes.

### Added

#### Drawing and modeling

- Lines that close a loop on any plane become a face, and faces that enclose a space become a solid. (83053b9f)
- Moving, rotating, scaling, or copying drawn shapes so they close a loop or a space makes the face or solid too. (83053b9f)
- Lock an Object, group, or component so nothing changes it until you unlock it; `.skp` locks come and go with the file. (7df8621f)
- Flip mirrors a selection across an axis plane or any face, with an optional mirrored copy. (ef1c2701)
- Union, Subtract, and Intersect take any number of solids in one undo step. (80c48cb0)
- Eraser (`E`) erases a drawn line with a click, or every line you drag across. (8ae7b877)
- Copies of an Object or group are linked: edit one and all change. Unlink makes a copy ordinary again. (cde97e1a, d9a92541)
- Edit ▸ Link identical copies joins look-alike Objects, mirrored ones included, into one linked set. (73ee1230)
- Move lays copies out as a grid when you type two counts, such as `x4,x3`. (3f322d95)
- From Point: corners you rest the cursor on lend dashed reference lines that the cursor snaps to. (83053b9f)
- Push/Pull tints the face it will move before you click: orange for a push, blue for a new object. (c0238bbd)
- Move, Rotate, and Scale highlight what the first click will take. (f5353798, @DaveMDS)
- Make Solid works on selected sketches, and marks open edges and overlapping faces in red. (83053b9f)
- Follow Me around a drawn circle makes an exact sphere, torus, or cone. (8e8ba5d8)

#### Library

- Sources: browse, add, and follow items other people publish on GitHub, GitLab, Codeberg, or any `https` site. (701b4389)
- View in 3D turns a Library item around, with part sizes and X-ray, without inserting it. (08871e9d)
- A bar offers Update All, Review…, or Later when the Library holds a newer version of a part in your model. (fb2e18f6)
- Edit opens a Library item's own file; saving replaces the item and offers the change to models that use it. (3e494622)
- Library tiles, the Components panel, and the Outliner mark parts that are newer in the Library or changed here. (3e494622, fb2e18f6)
- `<hew-viewer>` shows a `.hew` model on your own website; each release has a `hew-viewer-vX.Y.Z.zip` to upload. (08871e9d)
- `hew-cli library index` writes the `hew.json` a source needs, and `hew-cli` is now a separate download. (701b4389)

#### Interface and languages

- Keyboard shortcuts are yours to set in Settings ▸ Controls: any command, any number of keys. (72c9a2af, [#39], @DaveMDS)
- A view die in the top-right corner: click a face or corner for that view, drag to orbit, Home to reset. (af50fb11, 2b5cd5db)
- Plane pips under the die show, and lock, the plane the next drawing click lands on. (af50fb11)
- German interface, translated by Torsten Galke. (c137070c, [#136], @torsga)
- Arabic interface with a right-to-left layout, translated by Amer Alhlhli. (92dfc4d6, [#97], @Alhlhli)
- An update window with release notes, Skip This Version, Remind Me Later, and optional automatic downloads. (a3b3f539)
- Object Info shows volume, surface area, and size. (ebbb8b9a)
- View ▸ Part Axes draws the axes of selected and open components. (f6e6ca1d)
- View ▸ Tangent Edges shows the lines where smooth surfaces join without a crease. (edeeac5f)
- `Ctrl+Y` is a second Redo on Windows and Linux. (ec8721e0)

#### Selection and guides

- Guides and annotations select together with objects: click, marquee, Select All, and Delete take the mix. (9ec02c7e, 830ab579, 40cf94ab, @DaveMDS)
- Move, Rotate, Scale, and Flip carry selected guides along, copies and arrays included. (c66178b2, @DaveMDS)
- Object Info counts a mixed selection by kind. (377fdff6, @DaveMDS)

#### Model Health

- Mend repairs cracked, pinched, or holed imported and scanned meshes in one undoable step. (63db4f1b)
- Rejoin as one solid merges a shape that was split into pieces back into one watertight Object. (b08db1d1)

#### API

- `dry_run` on a transaction rehearses an edit and reports what it would do, without changing the document. (4cb8ba1f)
- New commands: `hew.solid.from_faces`, `hew.solid.rejoin`, `hew.entity.lock`, and `hew.entity.unlock`. (83053b9f, b08db1d1, 7df8621f)
- `hew.library.status` and `hew.library.update` report and apply newer Library versions of placed parts. (fb2e18f6)
- Union, Subtract, and Intersect take an `operands` list, and `hew.selection.set` takes guides and annotations. (80c48cb0, b77b0f54, @DaveMDS)
- Drawing commands report `faces_closed` and `solid` when an edit closes a face or makes a solid. (83053b9f)
- `draw_line` and `draw_arc` refuse a point that misses an open end by under 0.1 mm with `endpoint_near_miss`. (036851d1)

### Changed

- The `.hew` format moves to manifest 33 and geometry 11. This release opens every older file; files it saves need 1.5.0 or later. (8e8ba5d8, 97daa122, 7df8621f)
- A snap to a point is that point: Line and the draw tools no longer drop a snapped point onto the ground. (83053b9f)
- Shapes drawn in empty space land on the axis plane facing the camera, as in SketchUp. (f23fc98b)
- At a corner or edge shared by two faces, a shape starts on the face the cursor leans toward. (f23fc98b)
- A colored ring on the snap dot and an outline of the target face show the drawing plane; the large grid patch is gone. (af50fb11)
- Line's arrow-key axis lock covers one segment, as in SketchUp. (83053b9f)
- Painting a face paints its whole curved surface, not one facet. (036851d1)
- Tangent lines, such as where a rounded corner meets a straight wall, are hidden by default. (edeeac5f)
- The Orbit, Top, Iso, and Front chips are removed; the view die covers standard views. (af50fb11)
- A `.skp` file's background, sky, and ground colors are no longer applied, so imports look right in the dark theme. (534eef7a)
- The selection dock offers Union, Subtract, and Intersect for several solids, and Follow Me for a drawn shape. (80c48cb0, edeeac5f)
- Eraser, Paint, and Position Texture sit with Select at the top of the Tools menu. (edeeac5f)
- The measurement box defaults to the bottom-right corner. (af50fb11)

### Fixed

#### Saving and opening

- A document that changes while Save is writing is no longer marked saved, and its recovery copy is kept. (6d889cfd, [#90], @chipset)
- A desktop Save that fails leaves the previous file intact. (75a1fb53, [#89], @chipset)
- Adding a color, texture, tag, or scene marks the document unsaved, so the close prompt and autosave see it. (48197486)
- A face the kernel accepted reopens on the same plane instead of sometimes failing as "not flat". (97daa122)
- A line drawn on an outside object while a component is open no longer saves a file Hew cannot load. (0285a2e4, [#103])
- A file of an unknown kind says "Hew cannot open this kind of file." instead of a COLLADA error. (cf37863e)
- A recovered document that asks where to save now says why. (cc9ade26)

#### Modeling and selection

- Orbiting and hovering stay responsive on large models. (dcee1fce)
- Follow Me around a round face no longer leaves a split facet, which showed as six stray lines in the Outliner. (136d688e)
- Push/Pull no longer refuses a push that a far-off corner would not hit, such as a block on a cylinder. (28b6110e, [#93], [#77])
- Follow Me on a closed path no longer treats a straight-through point as a corner. (28b6110e, [#75])
- Lines drawn inside a component draw, pick, and select as they should, nested ones included. (ca5e63b8, 6ccb4bbf, df989029)
- Unions and cuts on imported or scanned meshes that are flat only to import precision no longer refuse. (c6c09f2e)
- Pushing a face clean through an Object keeps the Object's name and tags. (83053b9f)
- Copy, Cut, and Paste carry drawn shapes, and linear dimensions follow the shapes they measure. (0285a2e4, [#98])
- Clicking a solid no longer selects a guide or dimension hidden behind it. (9de00c2a, [#104])
- Short edges are no longer misread as crossing or touching; the tolerance is the same at every scale. (534846de)
- Undo works after a split drawn from a point where two collinear edges met. (1eaad8f9)
- The app and the CLI compute the same geometry bit for bit. (fbecffcf)
- Smaller fixes: Paint on a whole selection, open errors that vanished, `Model.hew.hew` in the save panel, and others. (8c00a020)

#### Import and export

- STL export keeps valid small facets and their winding, and a sub-micron solid no longer exports as an empty file. (9c8e8071, 0cb2150f, @EZOGuitars)
- Imported edges draw as plain edges, and a `.skp` file's fills and camera angle are kept. (0ec1cdbd)
- Imported shells with holes, such as a washer, face outward, and copies of a group keep their own loose lines. (971f8caf)
- glTF import keeps small solids that sit far from the origin. (b5cf9e5b, [#88], @chipset)
- Headless renders, prints, and CLI snapshots show embedded PNG and JPEG textures. (a875fe32, [#61])

#### Desktop and updates

- Linux: `.deb` and `.rpm` installs update from inside Hew. (3706138b)
- Linux: Flatpak, Arch, and Gentoo copies show the command that updates them instead of failing to install. (3706138b)
- An update that cannot be installed points to the Download page. (3706138b)
- Windows: `hew --version` and `--help` print to a pipe, and Settings opens wide enough for its tabs. (e8241758)
- `hew-cli` reads a closed live socket as closed on macOS instead of reporting an I/O error. (6f7c14c7)

#### Services

- The Open on Phone relay holds a document's capacity budget until its upload and download finish, and closes stalled downloads. (41ae5f52, [#84], @chipset)
- Bug reports: each client has a limit on unfinished uploads, and the app says when an earlier upload is the cause. (6d28461d, [#82], @chipset)

### Security

- The file loader checks every count against the bytes left before allocating, so a malformed file is refused. (c3258335, [#81], @chipset)
- Crash recovery and import stay within the file permissions the system dialogs granted. (6e6311e4, [#80], @chipset)
- Updated `url` to 2.5.9 (RUSTSEC-2026-0592) and `cookie` to 0.18.3 (RUSTSEC-2026-0594) in the desktop shell. (771ff7ac, e4a32e61)
- Report admin pages answer only on their own host; every other host gets a 404 before authentication. (8dbf6604)
- hew3d.com: updated Astro to 7.4.7 for a security advisory. (e6ba4f35)
- Both Worker lockfiles are now audited in CI, and transitive pins are patched; the production audit is clean. (7eb0b61d)

### Development

- Unfinished features are compiled out of release builds behind a preview wall, which also covers code loading. (bf75a1ff, 95e20693)
- `preview` is a commit type for work behind the wall. (5409739c)
- The update window shows release notes written for users, from `docs/releases/<version>.md`, with the changelog section as the fallback. (f3688144)
- `crates/wasm-viewer` is a second, read-only WASM boundary crate, and shared picking and meshing code moved into the kernel crates. (08871e9d)
- Kernel math goes through `libm` on every target, and CI checks the determinism golden on macOS and Windows. (fbecffcf, af251392)
- `scripts/verify.sh --changed` runs only what a change reaches, and the full verify gate is faster with no test dropped. (4c1eb0de, 1f4ac0bd)
- The full gate runs a browser smoke set; CI runs the whole E2E suite, and WebKit runs nightly. (da522c01, be64723b)
- CI runs as parallel lanes. (4ddc528e)
- The verify gate passes on Windows, and the Windows desktop app builds nightly. (16b34620, 991bc2a1)
- Pre-release tags build without touching production, each effort deployed to its own Pages branch. (478ac192, cf722ded)
- A shipped language may lag behind the source text; untranslated strings show in English. (847b8c2f)
- An API scoreboard records which modeling cases build and which refuse. (0ae12219)
- The bug-report service has read-only JSON routes and admin pages with batch triage, delete, and download. (708daa50, 8dbf6604)
- Kernel integration tests build as one binary. (dba11d3e)
- Updated Rust to 1.100.0, Tauri to 2.12, and three.js to 0.187. (5c101d66, e4a32e61, 6829b156)
- `AGENTS.md` points coding agents at the project instructions. (8bbd52bd)

## [1.4.0] (2026-11-08) - The "All In" Release

Hew now opens and saves every SketchUp file there is, from SketchUp 3
through SketchUp 2027. Save writes the file back in the version it came in.
Save As writes any version, including the ones SketchUp itself stopped
writing years ago, so a 2027 model can go out as a SketchUp 8 file and come
back. More of what a file holds survives the round trip: layer folders,
scene timing, guide dash patterns, the section plane's look, Match Photo
cameras, geo-location, and physically based materials, which also brings
Metallic and Roughness sliders to the material palette.

Modeling got the pieces that SketchUp hands kept reaching for. A Ctrl or
Cmd tap keeps a drawn shape off the face under it, and drawing is now
color-coded: blue for a shape that becomes a new object, orange for one
that is part of a solid. Two new snaps find the point where an edge pierces
a face and the line where two objects' faces meet. Editing one copy of a
component leaves the other copies in view and moving with every change.
Guides can be moved, rotated, and copied in rows and fans. A whole line is
dimensioned with one click.

This is also the first release with a wave of outside work: eight pull
requests from two new contributors, covering the guide tools, the one-click
dimension, three selection fixes, resizable tray sections, and the Flatpak
install fix. Eight user-reported bugs are fixed, along with two kernel
faults found by fuzzing. Reporters can now hear back from Help ▸ Sent
Reports without an account, and beta.hew3d.com runs what the next release
will be.

### Added

- **SketchUp files:** Hew opens and saves every SketchUp version, from SketchUp 3 through 2027: releases 3 to 8 and 2013 to 2020 (the stream container, each saved in its own release's layout) as well as the container that SketchUp 2021 and later save. Save writes back in the format a file was opened in; Save As and Export offer the 2021-and-later format and an "Older SketchUp versions" group. A file is read by its content, not its header's version label. What an older release cannot hold is reported in a short list after the save.
- **SketchUp files:** A 2021-and-later save is written by content at revision 17 or 18. The "Avoid features older SketchUp versions cannot open" option (`compat` on `hew.doc.save` and `hew.doc.export`) writes revision 17, leaving out layer folders, hatch patterns, PBR materials, environments, snaps, procedures, page extras and the coordinate system. Revision, not the header's version, decides what SketchUp opens: revision 18 and below open in SketchUp 2027, and SketchUp 2027 desktop refuses a hand-edited file of revision 19 or above (the web app accepted it; no real file above 18 exists). A `compat` save to a target other than the 2021-and-later container is refused with `format_mismatch`. SketchUp 2021 to 2025 are supported: they use the same container, and the files to hand them are the revision 17 ones.
- **SketchUp files:** Layer folders map to tags and back. A scene's timing, a guide's dash and the section plane's look are kept.

- **Drawing:** Tap Ctrl (⌘ on a Mac) on any draw tool to detach the shape from the face or drawing under it. Push/Pull turns a detached shape into a new object instead of changing the face. The cursor shows a small + while Detach is on, and the outline being drawn is orange when the shape will join the face and blue when it stays detached.
- **Drawing:** Drawing now has two colors. Blue drawing belongs to no solid and pushes into a new object; orange drawing is part of a solid's face and pushes the solid itself. The outline you draw on the ground or in empty space is blue, and one you draw on a face is orange until you detach it. Push/Pull ghosts follow the same rule: orange where the solid grows, red where it loses material, and blue where a new object appears, including when you push a free shape inward. Offset shows its preview in the color of the shape it starts from.

- **SketchUp files:** Guide lines keep their dash pattern (dashed, dotted, long dashes, dash-dot or any other), draw with it, and save back with it. A camera set to a photo (Match Photo) keeps its image width and ratio through a save back until you move the view. A file's section-cut outline color and width are drawn, and its section fill, active section color, guide color and guide visibility settings are kept. Hew's own format is now manifest format 24.

- **SketchUp files:** A model's geo-location (its coordinate reference system: name, datum, projection, unit, and the origin's easting, northing and height) now opens with the file, shows at the top of Model Info, and is written back to a SketchUp 2021-and-later file with every field the file held. It is also stored in Hew's own format (manifest format 25) and can be read and set through `hew.geo.get` and `hew.geo.set`, one undo step each. Older SketchUp formats have no such record and leave it out.

- **SketchUp files:** Physically based materials open with the file: a material's metallic and roughness settings are drawn in the viewport (approximated with a Phong shading model), along with its metallic, roughness, normal and occlusion maps, and a save back writes them with everything else the file held about the material (workflow, enabled maps, normal-map style). The material palette has Metallic and Roughness sliders, and `hew.material.set_pbr` sets them, one undo step each. They are also stored in Hew's own format (manifest format 26).

- **SketchUp files:** Opening a file that holds things Hew keeps through a save back but cannot show or edit (hatch patterns, environments, snaps, procedures, layer line styles, the current style record, layer page behaviours) now says so in one line of the open report, with a count for each kind.

- **Guides:** Move and Rotate now take a guide like any selection. With nothing selected, click a guide to move it, or set the Rotate pivot on a guide to turn it. Axis locks, typed values, and the copy toggle all work, including `6x` and `6/` for a row or a fan of evenly spaced copies. A guide you click is selected only for that gesture. [#91] [#78] [#94]
- **Dimensions:** Click a line itself, rather than a point on it, to dimension its whole length: both ends are taken at once and you go straight to placing the dimension. Works on a solid's edge and on a drawn line, inside a component too. [#70]
- **Snapping:** Hew now snaps where an edge of one object passes through the face of another, such as a panel set into a wall. It reads as an Intersection, and the Tape Measure hint says "where the edge meets the face".
- **Snapping:** A new On Intersection Line snap follows the line where a face of one object meets a face of another, such as where a slab passes through a wall. Objects never merge, so it is no real edge, but it is a line you can see and slide along. It works in Shaded and X-ray, and its middle and ends are snap points too. [#63]
- **Components:** While you edit one copy of a component, the other copies stay visible and update with every change, as in SketchUp. A Push/Pull, Offset, Move, Rotate, or Scale drag previews on every copy before you click. Hovering a face of a component you are not editing now says how to get into it.
- **Selection:** While a component, group, or object is open for editing, clicks reach it through whatever is in front of it, so a component sunk partly into a solid can be edited without turning on X-ray. Everything outside the open item is ignored by picks in Shaded and X-ray.
- **Help:** Sent Reports follows a bug report you sent. Leave "Let me know what happens with this report" ticked in Report Bug and you can read replies and status, answer, and attach another file from Help ▸ Sent Reports, with no account or email address. A notice appears when something new arrives.
- **Panels:** Drag the handle at the bottom of a long tray section to give it more or less height, or focus the handle and use the Up and Down arrow keys. Sections keep their automatic height until you resize one. [#42]

### Changed

- **Format:** The `.hew` format moves from manifest version 22 to 26 (detached drawing, guide dash and section look, geo-location, physically based materials). Hew opens every older file, but a file saved with these features needs this release or later.

- **Subtract:** A Subtract that would remove nothing, because the cutter misses the target or only touches it, is now refused with "Nothing was cut away" instead of quietly handing back the target and using up the cutter. Both shapes stay where they are, so you can move the cutter and try again. Follow Me still merges a sweep that engulfs its base.
- **License:** The logo, mark, app icons, and brand sheet are now licensed CC BY 4.0, so app launchers and package catalogs can bundle them with attribution. The license grants no trademark rights.

### Fixed

- **Push/Pull:** The hint for the Ctrl/⌘ new-object toggle now refreshes the moment you tap the key.
- **Selection:** A drag that encloses an object no longer sometimes selects nothing. A left-to-right (window) drag now also picks an object that it covers at least 80% of on screen and touches. Window is a solid blue box tagged Window and crossing is a dashed green one tagged Crossing, with the status bar explaining each, and selecting over a large model takes milliseconds instead of seconds.
- **Selection:** A line lying along a guide or an axis can be selected by clicking it, from any distance the snap holds at. Guides and dimension lines also stay clickable when you are zoomed in on one that runs into the distance. [#67] [#69]
- **Components:** Copy, Cut and Paste of a component instance now places another instance of the same component, so editing either copy edits both and the Components panel keeps one entry with its count raised. Before, a pasted copy was unlinked from the original.
- **Undo:** A circle drawn tangent to a face's edge could leave Undo unable to step back past a merge of the regions around it. Undo now unwinds it.
- **Export:** STL, glTF, and USDZ exports leave out the rare hairline-thin triangle that would flip direction when rounded to the file's precision, which a slicer or viewer read as a facet facing into the solid. The same filter keeps such triangles out of the viewport. Ordinary exports are byte-for-byte what they were.
- **Open on Phone:** The share relay's route is now declared with the Worker, so a redeploy cannot drop it, and a scheduled check watches the live service. This fixes "could not reach the share server (status 405)".
- **COLLADA:** `.dae` files from exporters that leave out the created and modified dates now import instead of failing with "expected <created>".
- **Linux:** The Flatpak install commands and bundle now install Hew and its GNOME runtime in the same scope, with Hew supplying updates and Flathub the runtime, which is meant to fix "runtime not found" on systems where Flathub is configured per user. [#48]

### Security

- **All:** Updated the zip crate to 9.0.5 for CVE-2026-115905 (GHSA-m665-v7pm-7grj), a mismatch between an entry's local and central headers that could hide a file from checks.

## [1.3.1] (2026-10-26) - The "Safe to Reopen" Release

A fix for several ways Hew could save a file it then could not open, or stop
with an error when it saved. If you wrapped part of a group in a component
while editing that group, closed the group, and saved, the file could come
back with "This file is damaged and can't be opened." Ungrouping inside a
component you were editing could do the same, or crash Hew at the next
autosave. Nested editing, where one group or component is open inside another,
had a few more ways to get there. All are fixed.

### Fixed

- **Components:** Making a component out of something inside a group you are editing, then closing the group, left that item listed in both places. The file saved, and then would not open. Closing the group now leaves the item in its new component.
- **Components:** Deleting every part of a component while editing it used to delete the component, even when another component still held a copy of it. That left the copy pointing at nothing, and the saved file would not open. Such a component now stays, empty, until you delete the one that holds it.
- **Components:** Ungrouping a group inside a component you were editing took the group's contents out of the component's list, so Hew could stop with an error the next time it saved, autosave included, or save a file that would not open. The contents now stay in the component.
- **Groups:** Grouping some items inside a group you were editing, then ungrouping them again, listed those items twice when you finished editing, and the saved file would not open. They now stay as they were.
- **Components:** Placing a component while a group inside that same component was open could put the component inside itself, and a long enough chain of components inside components could go past the depth Hew allows. Both saved a file that would not open. Hew now refuses the placement instead.

## [1.3.0] (2026-10-24) - The "Second Nature" Release

More tools now do what a SketchUp hand expects without thinking about it.  Every
two-point tool takes click-drag-release as well as click-click, a typed length
goes straight up the blue axis, Standard views keep your zoom, an arrow key
after the first click still locks the plane, and two objects' edges snap where
they cross. And a model can start from a picture: drop a floor plan or a photo
on the viewport, size it by drag, by a typed width, or with the Tape Measure,
and trace over it.

Also new: tools for examining a model. X-ray and Wireframe lets you see inside a
model and a new selection path "breadcrumb" shows you exactly what nested object
you are interacting with.

And more: Revert to Saved, a Precision setting that marks a rounded readout, a
View pane in Settings, sorted and filtered panels, and an interface that is
ready to be translated. Eight user-reported bugs are fixed, along with three
kernel faults found by fuzzing.

### Added

- **Import Image:** File ▸ Import Image…, or a PNG or JPEG dropped on the viewport, places a reference picture on the ground or on any face. A click sets one corner, and dragging or typing a width sets its size with the proportions kept; the Tape Measure resizes it afterward like any part.
- **Selection:** A strip at the top of the viewport reads the path from Model down to what the click landed on (Model › Kitchen › Base Cabinets › Door). Click a crumb to select that level, double-click to open it. With the Select tool idle, the hover hint names the object under the cursor and its parent, and Object Info shows the same path.
- **Draw:** Click-drag-release works for every tool with a start point and an end point, alongside click-click. A press and a release on the same spot is still a click. [#52]
- **View:** X-ray and Wireframe, on the View menu and in the command palette. X-ray draws every face see-through, and everything behind a face can be snapped to and selected; Wireframe draws edges only. The mode is per window and not saved in the file, as in SketchUp. [#51]
- **Snapping:** Where one object's edge crosses another's, the crossing is a snap point. Line starts from it, and the Tape Measure measures from it instead of starting a guide. [#51]
- **Units:** A Precision choice, kept per display format. Meters, centimeters, millimeters, and decimal inches offer zero to six decimals; fractional and architectural inches offer 1' down to 1/64"; every format also offers Exact. A readout that was rounded carries a leading `~`, and one that was not shows no mark. The defaults are the rounding each format always had.
- **Settings:** A View pane: zoom wheel speed, smooth camera moves on or off, the inference hint and the tool pointer at the cursor, and the Measurements box at the top or the bottom of the viewport. [#26]
- **Settings:** A Language setting. Every string in the interface, the desktop menus included, now comes from a translation catalog, so Hew can be translated without touching code. English is the only language offered so far; a Japanese catalog is in the repository waiting for a translator, and `docs/LOCALIZATION.md` says how to add one. [#54]
- **File:** Revert to Saved, after Save As, re-reads the saved file into the same window after one confirmation. The API gains `hew.doc.revert`.
- **Panels:** The Materials palette and the Components panel list by name. The Outliner has a sort control (document order, name, kind) next to its filter, and the Tags pane gets the same filter box the other panels have.
- **Object Info:** Clicking a tag chip selects that tag in the Tags pane. A new Materials row lists every material on the selection, a group's or component's contents included; clicking one selects it in the Materials pane.
- **Push/Pull:** The preview is tinted by mode: orange for a plain pull, blue for extrude-as-new, red for a cut. Toggling the mode mid-gesture changes the color. [#41]
- **Keyboard:** Tool shortcuts follow the letter a key produces, so AZERTY, Dvorak, and other layouts keep their key caps; a key that produces no letter falls back to its physical position.

### Changed

- **Camera:** Top, Bottom, Front, Back, Left, and Right keep the current zoom and orbit target, so switching views no longer changes the on-screen scale. Iso still frames the whole model. [#52]
- **Draw:** A circle touching a face's edge at exactly one point now makes a face, like a circle that crosses the edge. The face keeps its hole where the circle touches. [#43]
- **Line:** Clicking the last placed point again finishes the chain whatever the pace. It used to be refused as the same point unless the click came fast enough to count as a double-click. [#36]
- **Dimensions:** Arrowheads are a fixed size on screen, tied to the label text, and never cover more than about 60 percent of the line. A 2 cm dimension used to carry two heads that crossed over each other. Label ink is the color the theme intends; the light theme's text had read mid-gray. [#36]

### Fixed

- **Draw:** A typed length with the cursor straight above or below the first point did nothing, for Line and for the Arc chord, and a click there was refused or ignored. Both now go up the blue axis. [#51]
- **Draw:** An arrow key pressed after the first click on a corner where faces meet was dropped, so a shape on a box at the origin could not be moved to the ground. It now moves the shape onto the locked plane, as pressing the arrow before the click does, and holding an arrow no longer toggles the lock on every repeat. [#51]
- **Library:** Typing a name with digits in Save to Library retyped the last rectangle. Keys that land in a text field or a dialog no longer reach the active tool. [#36]
- **Groups:** Opening any unnamed group showed "Editing Group 1". The label now matches the Outliner's numbering, and the selection path follows it.
- **Command palette:** After a click on the window's title bar or a scrollbar, the arrow keys and Enter went dead and bare-letter tool shortcuts fired instead. [#38]
- **Undo:** Saving after undoing and redoing the deletion of a component crashed when a sketch had been drawn into the component between the two. A definition's sketches now follow the definition's own hidden flag.
- **Undo:** Undoing a paint after a split and its undo left the paint in place; redoing a paint on half of a split after both were undone left that half bare; and a Position Texture, Replace Material, or Delete Material whose face had been rebuilt refused every undo. Each recorded face is now found again by its geometry.
- **Kernel:** A cut through a face whose hole touches the outer edge at one point was accepted or refused depending on which edge the hole touched and which way the cut was drawn, and a cut that went through could fail to redo. A hole's side is now decided from its own points.
- **Export:** A cylinder band beside a tangent circle exported to STL at its stored facets instead of re-faceted, and a loose line lying along an edge of a face was freed by a boolean or left behind by a push on two of the face's four sides.
- **Materials:** An imported textured face slid its texture when it was moved, rotated, or opened, and a resized picture tiled its image instead of stretching it.
- **Desktop:** On Linux, the first click after moving, resizing, or refocusing the window by its title bar was ignored.

### Security

- **Desktop:** Updated rustls-webpki to 0.103.16 and webpki-root-certs to 1.0.10 for RUSTSEC-2026-0382 and -0383, and replaced the yanked clipboard-win 5.4.1 with 5.4.3.
- **All:** Updated tokio to 1.53.3 for RUSTSEC-2026-0386, Vite to 8.2.4, and Astro to 7.3.3.

## [1.2.3] (2026-10-19) - The "Room to Spare" Release

Big SketchUp files now open. v1.2.2 made Hew say clearly when a model ran it
out of memory; this release makes that far less likely. Opening a `.skp` takes
a fraction of the memory it did, so the furnished house that v1.2.2 could only
refuse now opens with room to spare. Also fixed: double-clicking a `.hew` file
on macOS while Hew wasn't running.

### Fixed

- **Desktop:** Double-clicking a `.hew` file on macOS while Hew was not running started Hew but never opened the file. The open arrived before the app had finished starting and was dropped; it now waits for the app to be ready.
- **Open:** A large SketchUp model takes far less memory to open, so models that ran Hew out of memory now open. A furnished house of 1.8 million faces (a 443 MB `.skp`) needed more than the 4 GB Hew can use; it now opens with room to spare. Four things cost that memory and no longer do: a model's loose geometry came in as thousands of pieces, each carrying the whole model's list of soft edges; the snapping index copied every component's geometry at open, where it now reads a component the first time a snap or pick reaches one of its copies; the kernel kept a second copy of every render mesh the view already held; and the document's element storage was sized by doubling. Every edit on such a model also serialized the whole document for a diagnostic digest, seconds of work and a second copy of the model each time; a document of more than 50,000 faces now skips the digest. The log line for an open records the kernel's memory.

## [1.2.2] (2026-10-18) - The "Big Files Too" Release

A bug report about a SketchUp file that wouldn't open specifically because it
was too big would never arrive, since there was an arbitrary 90 MB limit. A file
that big typically means Hew ran out of memory opening it, and Hew didn't make
that clear either. It does now.

### Fixed

- **Open:** A model that needs more memory than Hew can use (4 GB) used to end on an internal-error screen quoting "recursive use of an object". Now the screen says the model is too large to open, how big the file was, and what may bring it down to size in SketchUp. The same goes for an import.
- **Report Bug:** A report can now carry up to 1 GB compressed, up from 90 MB, so the SketchUp files large enough to run Hew out of memory arrive with the report about them. A report that still has to leave out the file that didn't open now says so, and names the file, its size, and the error it failed with. Such a report used to arrive with no sign that anything had been left out.

## [1.2.1] (2026-10-17) - The "File That Didn't Open" Release

A bug report about a SketchUp file that wouldn't open arrived without the file,
and with no way to ask for it. Now a file that won't open goes with the report,
and a file that only half-downloaded says so instead of failing in confusing
ways.

### Added

- **Report Bug:** When a file won't open, Help ▸ Report Bug lists it as **File that didn't open** and sends it byte for byte unless you untick it. That covers a `.skp`, an imported file, and your own `.hew`. After an internal error, the banner offers Report Bug next to Reload, since reloading forgets the file.

### Fixed

- **Open:** A file cut short by a download or copy that didn't finish says so and asks for a fresh copy. A cut-short 2017 `.skp` used to open as an empty model. Now it's refused when none of it can be read, and opens with a notice that parts may be missing when some of it can. A cut-short 2026 `.skp` or `.hew` no longer says it isn't a SketchUp file or a Hew document.
- **Format:** A saved `.hew` records the Hew release that saved it. Every release through 1.2.0 wrote 0.1.0. The format is otherwise unchanged, so 1.2.0 opens files saved by 1.2.1.

### Security

- **All:** Updated the zip crate to 9 for RUSTSEC-2026-0367, -0368, and -0369. The desktop updater no longer carries the older zip at all.
- **Desktop:** Updated rustls to 0.23.46 for RUSTSEC-2026-0346 through -0349.

## [1.2.0] (2026-10-12) - The "Going Native" Release

SketchUp files become a *working format* in this release and no longer just a
format that can be imported. Open a 2017 or 2026 `.skp` file as a document, see
that it looks the way it does in SketchUp, then save it back in the format it
came in. This does mean both read and write for both formats (imported 3D
Warehouse components now work) and features not yet supported in Hew are
persisted as-is, so those bits aren't lost. You can essentially treat Hew as an
app for editing SketchUp files natively.

Also, drawing on a solid's face now works the way drawing on the ground does,
and you can fly through a model with classic WASD controls.

### Added

- **SketchUp files:** A `.skp` opens as a document and Save writes it back in the format it came in: the 2026 format every current SketchUp saves, or the 2017 one. Save As and Export write either. Open Recent and drag-and-drop take `.skp` too, and on macOS Hew appears under Open With.
- **SketchUp files:** An opened model looks as it does in SketchUp, scene by scene: cameras, hidden objects and tags, section cuts, the style's backdrop and axes, guides, dimensions and leader text, images, paint on a face's back, and lines that bound no face.
- **SketchUp files:** The first save to `.skp` that has to simplify something lists what changed, once per document, with a button that saves a `.hew` copy.
- **SketchUp files:** Large models open in steps behind a progress bar, and much faster than before.
- **Make Solid:** Object ▸ Make Solid… and the Model Health window show which imported objects aren't solid and why, then close openings, rejoin split shapes, and thicken panels, one kind at a time.
- **Fly:** Hold the right mouse button to fly: the mouse looks, W, A, S, and D move, E and Q climb and descend, Shift sprints, and the wheel sets the speed. Camera ▸ Fly keeps flying without the button. A tool in the middle of a shape keeps going underneath.
- **Draw:** A solid's face works like the ground. Shapes drawn there can touch, cross, or overhang its edges and split the face into regions, and a shape hanging over the edge becomes a part that pushes or pulls the solid plus a part that makes a new object.
- **Layout:** The tool rail shrinks to icons, the tray hides, and the contextual dock can be turned off, from the View menu or the command palette. [#22]
- **API:** The live API reaches every open window: list, open, close, focus, and attach documents by id, and address one call with `--document` in hew-cli. `hew.doc.import` works live.
- **API:** Create textured materials, position a texture on a face, replace one material with another, and save materials to the Library and insert them.
- **API:** `hew.doc.health` and `hew.solid.cap`, `thicken`, `delete_faces`, and `mark_surface` do what Make Solid does.

### Changed

- **Format:** The `.hew` format moves from manifest version 17 to 22 and from geometry version 7 to 8. Hew 1.2 opens every older file, but a file saved by 1.2 needs Hew 1.2 or later.
- **Camera:** Right-drag flies instead of panning. Pan with Shift and a middle drag, or with the Pan tool.
- **SketchUp files:** A `.skp` from a release the reader can't decode yet (anything but 2017 or 2026) is refused with its version and both ways to re-save it: in any current SketchUp, or as SketchUp 2017.

### Fixed

- **Rectangle:** On a face or a wall, the W,D readout and a typed pair read width across the surface, then height up it, in the order typing them back builds. A rectangle typed on a wall grows right and up as the wall reads on screen. [#20]
- **Object Info:** Changing a circle's Segments repaints at once, and an object given a hidden tag hides at once instead of after the next unrelated change. [#31]
- **Command palette:** Enter runs the highlighted row, hovering no longer steals the selection after a re-rank, and clicking empty space in the dialog keeps the keyboard in the search field. [#38]
- **Draw:** A value clicked on a face is exactly the value the measurements box showed.
- **API:** `hew.meta.documents` listed no documents.

## [1.1.0] (2026-09-16) - The "User Feedback" Release

Hew had no users before 1.0 and so this is the first one incorporating
user feedback... and there was a lot of that! As a result, this release
has the most changes of any Hew release to date.

Most of these changes are "muscle memory" changes for SketchUp users: type a
size after a click, Shift to pan mid-orbit, *all* selection modifiers, and
Cut and Paste In Place (which also works in groups).

Plus, shapes drawn on solids are now editable, history has names and is
visible, materials and components can be tidied, and there are even more
ways to install on Linux and macOS (and Windows per-machine installs
work, too).

### Added

- **Draw:** Shapes drawn on a solid's face are editable before they are pushed: select, move, rotate, scale, offset, or delete them on the face. [#9]
- **Typed sizes:** Every tool accepts a typed measurement after its committing click too, and the shape redraws in place as one undo step.
- **Draw:** Hold Shift to pin the drawing plane under the cursor until Shift or Escape releases it (like the docs already claimed), so a shape can stand in empty space on that plane. [#14]
- **Edit:** Cut, Copy, Paste, and Paste In Place for the selection, with the clipboard shared across desktop windows. [#18]
- **Groups:** Move parts into or out of a group by dragging in the Outliner, or by Cut, open the group, Paste In Place.
- **Selection:** Shift toggles, Ctrl/Cmd/Option adds, Shift with either subtracts; a triple click selects a connected shape; Select None and Invert Selection.
- **Camera:** Shift during an orbit drag switches to pan. Hold Ctrl/Cmd for a precise camera with no inertia; pressing it also stops a coasting view. [#5]
- **Undo:** Undo and Redo name what they will do, a Changes panel shows the session's timeline, and the unsaved-changes prompt lists what would be lost.
- **Draw:** Circles and arcs on a face stay true circles, with center, quadrant, and tangent snaps and smooth walls when pushed.
- **Outliner:** A filter field, a Model row that hides or shows everything, and show-all/hide-all on every group.
- **Materials:** Rename and delete materials from the Materials panel.
- **Components:** A Components panel lists every definition with a thumbnail and instance count, and can rename or delete one.
- **Purge Unused:** Remove unused materials and component definitions in one undoable step.
- **Report Bug:** Help ▸ Report Bug previews what a report contains, lets you untick parts, scrubs home paths, and sends or saves it. The crash screen can save a reproducer.
- **macOS:** A Homebrew tap: `brew install --cask hew3d/tap/hew` installs the app and puts `hew-cli` on the PATH. [#15]
- **Linux:** A signed pacman repository for Arch, a Gentoo overlay, and a signed Flatpak repository with a bundle on each release.
- **Windows:** The installer offers a per-machine install into Program Files as well as the per-user default.
- **API:** `hew.library` commands list, insert, save, and manage Library items from hew-cli and the MCP server. Groups get `hew.group.reparent`.
- **Docs:** Every Learn chapter opens with a captured demo clip, and a new section covers drawing on planes other than the ground.

### Changed

- **Push/Pull:** Hover picks the face first, so the cue near a corner no longer reads "Endpoint" and the drag anchors on the face being pushed.
- **Move and Rotate:** The copy toggle is Option on macOS and Ctrl on Windows and Linux. It was Option everywhere.
- **Camera:** Orbit and zoom pivot on the geometry under the cursor, so zoom no longer stops short of a detail on a large model.
- **Viewport:** Renders only when something changes. Idle CPU dropped about threefold in the foreground and tenfold in the background.
- **Saving:** Undo back to the saved state reads clean, so a change followed by its undo no longer prompts to save.
- **Follow Me:** Sweeps exactly the selected path; a single selected segment is no longer expanded to its connected run.
- **Linux:** The `.deb` carries a description, a desktop category, and the `.hew` file association; the association also applies on macOS and Windows.

### Fixed

- **Undo:** Undoing a vertex drag after undoing the extrusion that followed it crashed the kernel. [#12]
- **Draw:** A closed Line chain drawn on a face landed on the ground instead. Interior chains now imprint a sub-face, and chains that touch the boundary cut it per stretch. [#8]
- **Push/Pull:** A drawn shape standing in front of a solid's face lost the pick to the face behind it, with no way to choose. What is in front now wins. [#13]
- **Snapping:** On a face, the point snapped is the one the inference chip names, and an axis crossing an edge snaps as an intersection, so a corner-to-midpoint shape closes without a gap. [#11]
- **Push/Pull:** Pushing past a nearer wall facing the same way, or pulling out past a wall ahead, was refused. Both now carve or merge.
- **Draw:** A shape with one side along the face's own edge was refused; it now splits the face along that chord.
- **Draw:** A Line started on an edge or corner fell to the ground plane instead of the face the edge belongs to.
- **Snapping:** A ranking panic on dense floor plans broke every later snap until reload. Stacked corners in a plan view resolve to the nearest.
- **Dimensions:** In a Top view a dimension could land one endpoint on the floor. The first click now freezes the plane.
- **Units:** Imperial lengths with no integer part (`.75"`, `-.5`) were refused.
- **macOS:** Cmd+C, Cmd+V, and Cmd+A did not work in rename fields or in the Settings and Library windows.
- **Materials:** Double-clicking a material that was not yet selected did not open the rename editor.

### Security

- **Desktop:** Updated rustls to 0.23.45 for RUSTSEC-2026-0285.
- **All:** An audit of the Report Bug intake and everything new since 1.0. An upload is bounded in size, shape, and time, a guessed report id costs the service nothing, the log scrub covers any home folder, and a malformed arc claim is refused.

## [1.0.0] (2026-08-24) - The "Rock Solid" Release

Hew is now a use-it-every-day modeler: free, open source, and the same full app
on macOS, Windows, Linux, and in any modern browser with no account and no
reduced web tier.

The Library now works in the browser, the menus get a proper layout, and a
full-stack audit closes out the 0.x series.

### Added

- **Library:** Works in the browser, stored in the browser's own storage with nothing to set up.
- **Library:** On Chrome, Edge, and Brave, bind the Library to a folder on disk and let Dropbox, Nextcloud, or iCloud Drive carry it between machines.
- **Help:** Help ▸ Search finds any command by name.

### Changed

- **Menus:** One HIG-shaped layout on every platform. Object commands move from Edit to a new Object menu, panels move to View, and Draw and Tools are grouped by task.
- **Docs:** The website and user guide are rewritten for SketchUp users, with a feature-by-feature [comparison](https://hew3d.com/compare/sketchup/).
- **Tools:** The Axes tool is now Drawing Axes, so it no longer collides with View ▸ Axes.

### Fixed

- **Groups:** A group holding a component instance now moves as a whole.
- **Booleans:** Booleans on imported geometry no longer refuse themselves.
- **Web:** Two browser tabs can no longer overwrite each other's crash-recovery snapshot.
- **Rendering:** A sliver triangle no longer produces a bad face.

### Security

- **All:** An audit across the kernel, importers, relay, desktop shell, and browser build. A malformed model can no longer overflow an importer or pass a bad number into the kernel.

## [0.10.0] (2026-08-19) - The "Put It On Paper" Release

Hew can print. No, not 3D printing - paper, or a PDF, at an exact drawing scale.
Scaled floor plans, and 1:1 templates tiled across pages for gluing to a board
as a cut guide. SketchUp Make never had printing this good!

### Added

- **Print:** File ▸ Print Layout, with a Standard mode that prints what you see and a Scaled mode at any drawing scale (1:10, 1:1, 1" = 1').
- **Print:** A template larger than the page tiles across sheets with trim marks and an overlap margin for gluing.
- **Print:** Save PDF writes the PDF itself, so vectors stay vectors on every platform. Printing goes through the OS dialog at 100% / Actual Size.
- **Print:** Line art (white faces, black edges) alongside the full-color view; in Scaled mode it is true vector with hidden lines removed.
- **Export:** SVG line drawings, for laser cutters and CNC.
- **Print:** A cut list page lists every part with quantity and L × W × H.
- **Print:** Print every Scene as one drawing set, and a print sheet in Shop Mode.
- **API:** Printing and PDF export are available to hew-cli and agents.

### Security

- **All:** Updated the h2 crate to 0.4.16 for RUSTSEC-2026-0258.

## [0.9.0] (2026-08-17) - The "Making the Scene" Release

Scenes save a named view of a model. This includes the camera, what is hidden,
and the section plane. Set up the views you need before heading to the shop and
switch between them on the phone.

Also, self-hosting now covers Open on Phone, so a transfer can stay entirely on
your own network.

### Added

- **Scenes:** Named snapshots of the camera, hidden objects and tags, the section plane, and the grid, axes, and guides. Usable from Shop Mode and the API.
- **Self-hosting:** `hew-relay`, a static Linux binary that serves Open on Phone from your own origin, with a container image and a Proxmox LXC installer.
- **Desktop:** A setting points the Open on Phone QR code at your own server.
- **Tags:** Select everything a tag carries, rename a tag in place, and tag several objects at once.
- **Shop Mode:** The document menu lists recent models.

### Changed

- **File format:** Bumped to version 16 for Scenes and the section plane. Documents saved by 0.9.0 do not open in 0.8.0.
- **Desktop:** Opening a file already open in another window switches to that window.

## [0.8.0] (2026-08-15) - The "Hew on your Phone" Release

How can Hew be genuinely useful on a small screen? Enter "Shop Mode," a
dedicated mode, laser-focused on smartphones and touch screens. Tap a part for
its size, check the parts list, or see it in AR (iPhone/iPad only). Get the
file to the phone through any synced folder, or scan a QR code from the desktop
app for an end-to-end encrypted handoff.

Self-hosting the web app is more accessible, with a solid guide and a Proxmox
LXC script.

### Added

- **Shop Mode:** A read-only, touch-first viewer. Tap a part for its dimensions, browse a live parts sheet, measure with a loupe, isolate a part, and keep recent models offline.
- **Desktop:** File ▸ Open on Phone shows a QR code that loads the model in Shop Mode. The key travels only in the QR code; the relay sees ciphertext.
- **Export:** USDZ, and View in AR in Shop Mode on an iPhone or iPad.
- **Self-hosting:** A guide and a Proxmox LXC script for running the web app on your own machine.

### Fixed

- **Web:** Muted cross-origin errors no longer produce useless reproducer dumps on iOS home-screen installs.

## [0.7.2] (2026-08-11) - The "Update the code to match the docs" Release

Rewriting the Getting Started tutorial exposed a shortcut that differed between
platforms.

### Changed

- **Shortcuts:** The command palette is `Cmd+/` on macOS and `Ctrl+/` everywhere else.
- **Docs:** The [Getting Started](https://hew3d.com/learn/getting-started/) tutorial is rewritten to be easier to follow.

## [0.7.1] (2026-08-09) - First Bug Fix Release

### Fixed

- **Snapping:** Projected inference points were ignored under an axis lock, a regression from 0.4.0.

## [0.7.0] (2026-08-08) - Shared Library and Nested Components

Some parts are too useful to live in one model. The Library keeps components,
materials, and whole models for reuse, and components can finally contain other
components.

SketchUp imports honor groups and components properly.

### Added

- **Library:** Save components, materials, and models as plain `.hew` files in a folder you choose, then insert them into any document or open them to edit.
- **Components:** Definitions nest. A component can hold other components and groups, and all of them edit in place through any instance.

### Changed

- **File format:** Bumped to version 15 for nested definitions. Documents saved by 0.7.0 do not open in 0.6.0.
- **Import:** A plain SketchUp group imports as an Object, a nested group as a Group, and a component as a Component. Groups used to arrive as plain objects and components as componentized plain objects.
- **Build:** Every dependency is pinned and audited daily, so security fixes reach releases promptly.

## [0.6.0] (2026-08-05) - Public API and MCP

Hew can be driven from a shell, a script, or an AI agent. A new `hew-cli` builds
models headless or writes into the desktop document you already have open.

### Added

- **API:** The Hew API and `hew-cli`, which builds and edits models with no UI. `--live` drives the open desktop document instead.
- **MCP:** An MCP server in `hew-cli`, so an AI agent can model in Hew. See [docs/API_GUIDE.md](docs/API_GUIDE.md).
- **Desktop:** `hew-cli` ships inside the app on every platform. On Linux, prefer the `.deb` or `.rpm` over the AppImage to get it on the PATH.
- **Data:** Every entity has a stable ID that survives undo and save, and can carry attribute dictionaries for scripts.

### Changed

- **File format:** Bumped to version 14 for stable IDs and attributes. Documents saved by 0.6.0 do not open in 0.5.0.
- **Export:** glTF, STL, and 3MF share one writer and all keep colors.

## [0.5.0] (2026-08-01)

Groups and components used to support tools one at a time, so some tools did not
work inside them and others worked differently. Now they become plain geometry
for the length of an edit and every tool works.

### Added

- **Groups and components:** Every tool works inside an edit. A group's copy is a fresh copy; a component's copy is another instance.
- **Tape Measure:** Works on any plane and honors axis locks, modeled on SketchUp.
- **Tape Measure:** Type a new length inside a group or component edit to rescale just that part instead of the whole model.

## [0.4.0] (2026-07-30)

3D text, dimensions, a full camera system, texture positioning, and modeling
inside component definitions. One step closer to SketchUp parity.

### Added

- **3D Text:** Extruded solid text on any face or plane, with five bundled open-license fonts plus your system fonts.
- **Dimensions:** Linear and radial dimensions and leader text, saved with the document and legible at any zoom.
- **Camera:** Parallel Projection, typed Field of View, Zoom Window, and Position Camera, Look Around, and Walk.
- **Components:** Sketching, extrusion, Follow Me, booleans, slice, and transforms all work inside a definition and apply to every instance.
- **Textures:** Position Texture drags corner pins to move, rotate, scale, and shear a texture on a face, or type an exact angle or scale.
- **Paint:** Alt-click samples a face's material; Shift-click replaces that material everywhere, or within the clicked object with Ctrl/Cmd.
- **Rotate:** Rotational arrays, matching the linear arrays in Move.
- **Push/Pull:** Double-click a face to repeat the last distance; Ctrl/Cmd extrudes a new solid instead of stretching the existing one.
- **Tape Measure:** Measure between two points and type the length it should be to rescale the model.
- **Axes:** Place and orient the drawing origin anywhere on the model.
- **Axis locks:** An arrow key sets the lock at any point up to a shape's second click.
- **Materials:** A searchable palette, with the add-color and add-texture panels collapsed until needed.
- **Snapping:** The label says "projected" when a point is used as an alignment reference rather than as the point itself.

### Changed

- **File format:** Bumped to version 13 for annotations, the camera, and drawing axes. Documents saved by 0.4.0 do not open in 0.3.0.

### Fixed

- **Input:** Double-click did not register in Chromium-based browsers or the Windows desktop app.

## [0.3.0] (2026-07-22)

Sketches leave the ground, STL comes in, Follow Me grows up, and the desktop app
opens more than one window.

### Added

- **Draw:** Draw on any plane. Extend any sketch in place, or lock a drawing plane with the arrow keys.
- **Import:** STL, binary and ASCII, with healing, hollow-part reconstruction, and a units chooser.
- **Polygon:** Regular N-gons with a live typed side count, plus selectable polygon and circle centers.
- **Scale:** Non-uniform scale through a grip gizmo: stretch one axis, two, or all three.
- **Section Plane:** A non-destructive clipping plane for looking inside a model, with an offset-sweep widget.
- **Desktop:** Multiple windows, one Open dialog for every format, and opens that go to a new window instead of replacing unsaved work.
- **Object Info:** Shows bounding-box dimensions, so you can tell whether a part fits a 3D printer's print bed.
- **Circle:** Editable segment counts.

### Changed

- **File format:** Bumped to version 12 for polygons and other curve kinds. Documents saved by 0.3.0 do not open in 0.2.0.
- **Follow Me:** Profiles auto-orient to the path, corner starts and partial sweeps work, a face can be the profile, and spheres and tori render smooth.
- **Snapping:** Circle and polygon centers and quadrants pull harder than facet noise; Ctrl+Alt flattens the pull for the exact point.
- **Rotate:** Axis-locked Rotate is constrained to the pivot plane.

### Fixed

- **Viewport:** The origin axes no longer paint over linework.
- **Undo:** Undoing a sketch island move after other edits could resolve the wrong island.
- **Selection:** A drawn curve could not be selected from its own snap points.

## [0.2.0] (2026-07-18)

The first feature release after the MVP: two new tools and a round of polish.

### Added

- **Follow Me:** Sweep a profile along a path for moldings and pipes, or around an axis as a lathe for spheres, goblets, and cones.
- **Offset:** Inset or outset a profile, region, or face by a set distance.
- **Move:** Copy an object a set distance, then type `5x` to repeat it.
- **Groups:** Union, Subtract, and Intersect work on groups, and a group duplicates in one step.
- **Components:** Definition and instance names, and clear marking of which instances belong to which component.
- **Sketches:** Rotate a sketch out of plane, or copy an island off-plane onto its own sketch.
- **Tape Measure:** Lays down guides.
- **Viewport:** Guidance when the GPU is unavailable, with a software-rendering fallback.

### Changed

- **Selection:** A tool click on an object selects it and acts; there is no separate select step.
- **Move:** Dragging objects works as expected.
- **View:** Zoom Extents frames only what is visible.
- **Welcome:** Choose your units on the welcome screen instead of in Settings.

### Fixed

- **Push/Pull:** The direction no longer flips under drag noise, and a typed negative distance is honored.
- **Viewport:** Edges shimmered after orbiting.
- **Follow Me:** The path on a solid's face is directly pickable.
- **Snapping:** Circle centers snap reliably.
- **Tags:** Deleting a tag works and is undoable.

## [0.1.1] (2026-07-15)

### Fixed

- **Linux:** The AppImage failed to start on Ubuntu and other recent distributions because its bundled libwayland conflicted with the system's. No other changes from 0.1.0.

## [0.1.0] (2026-07-15)

The first public release: the minimum viable Hew, with the basic
modeling tools working and builds for every platform.

### Added

- **Draw:** Line, Rectangle, Circle, and Arc, on the ground or on any face, with inference snapping.
- **Push/Pull:** With a live preview. Every extrusion is a discrete, watertight solid, and objects never merge on their own.
- **Solids:** Union, Subtract, and Intersect, run only when you ask, and Slice to cut a solid along a plane.
- **Transform:** Move with copy, Rotate, and Scale.
- **Groups and components:** Non-destructive, with components that edit once and update everywhere.
- **Materials:** A palette, per-face and per-object paint, image textures, and per-material opacity.
- **Organization:** Tags with per-tag visibility, an Outliner, and construction guides.
- **Measure:** Tape Measure and Protractor, which measure or drop a guide.
- **Curves:** A drawn circle stays a circle underneath its facets, so exports can re-facet it at any smoothness.
- **Undo:** Grouped by gesture, on a deterministic kernel so the same steps always give the same result.
- **Import:** SketchUp 2017 `.skp` (clean-room, no SketchUp SDK), COLLADA `.dae`, and glTF.
- **Export:** glTF, STL, and 3MF.
- **Files:** The native `.hew` format, an open and documented container.
- **Units:** Metric, decimal inches, or feet-and-inches, with typed lengths in every tool.
- **Welcome:** A welcome screen with bundled sample models.
- **Refusals:** Anything Hew will not do, it explains and leaves the geometry untouched.
- **Platforms:** Native apps for macOS (signed and notarized), Windows, and Linux with a built-in updater, and the same app in the browser with offline support.

### Known issues

- **Linux:** The AppImage can fail to load on newer distributions. Fixed in 0.1.1.

[1.2.1]: https://github.com/hew3d/hew/compare/v1.2.0...v1.2.1
[1.2.0]: https://github.com/hew3d/hew/compare/v1.1.0...v1.2.0
[1.1.0]: https://github.com/hew3d/hew/compare/v1.0.0...v1.1.0
[1.0.0]: https://github.com/hew3d/hew/compare/v0.10.0...v1.0.0
[0.10.0]: https://github.com/hew3d/hew/compare/v0.9.0...v0.10.0
[0.9.0]: https://github.com/hew3d/hew/compare/v0.8.0...v0.9.0
[0.8.0]: https://github.com/hew3d/hew/compare/v0.7.2...v0.8.0
[0.7.2]: https://github.com/hew3d/hew/compare/v0.7.1...v0.7.2
[0.7.1]: https://github.com/hew3d/hew/compare/v0.7.0...v0.7.1
[0.7.0]: https://github.com/hew3d/hew/compare/v0.6.0...v0.7.0
[0.6.0]: https://github.com/hew3d/hew/compare/v0.5.0...v0.6.0
[0.5.0]: https://github.com/hew3d/hew/compare/v0.4.0...v0.5.0
[0.4.0]: https://github.com/hew3d/hew/compare/v0.3.0...v0.4.0
[0.3.0]: https://github.com/hew3d/hew/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/hew3d/hew/compare/v0.1.1...v0.2.0
[0.1.1]: https://github.com/hew3d/hew/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/hew3d/hew/releases/tag/v0.1.0

[#5]: https://github.com/hew3d/hew/issues/5
[#8]: https://github.com/hew3d/hew/issues/8
[#9]: https://github.com/hew3d/hew/issues/9
[#11]: https://github.com/hew3d/hew/issues/11
[#12]: https://github.com/hew3d/hew/issues/12
[#13]: https://github.com/hew3d/hew/issues/13
[#14]: https://github.com/hew3d/hew/issues/14
[#15]: https://github.com/hew3d/hew/issues/15
[#18]: https://github.com/hew3d/hew/issues/18
[#20]: https://github.com/hew3d/hew/pull/20
[#22]: https://github.com/hew3d/hew/issues/22
[#31]: https://github.com/hew3d/hew/pull/31
[#38]: https://github.com/hew3d/hew/issues/38
[#73]: https://github.com/hew3d/hew/issues/73
[#92]: https://github.com/hew3d/hew/issues/92
[#101]: https://github.com/hew3d/hew/issues/101
[#155]: https://github.com/hew3d/hew/issues/155
[#185]: https://github.com/hew3d/hew/issues/185
[#190]: https://github.com/hew3d/hew/issues/190
[#195]: https://github.com/hew3d/hew/pull/195
[#203]: https://github.com/hew3d/hew/pull/203
