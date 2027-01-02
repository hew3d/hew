---
title: "Settings and diagnostics"
description: "Language, units, how the viewport feels, how copies behave, keyboard shortcuts, theme, the Library folder, the server Open on Phone uses, plus Debug mode and a bug reporter that bundles everything a developer needs into one file."
order: 22
---

Open Settings with `⌘,` / `Ctrl+,`, the Hew ▸ Settings… menu on macOS, the gear at the right end of the menu bar elsewhere, or the command palette. Every change applies at once. There is no Save or OK button, and a change reaches every open window.

![Settings open on the Units page: three sample lengths under How lengths read, then Measurement system, Length format, and Precision](/docs/settings.webp)

Settings has ten pages: **General**, **Units**, **View**, **Editing**, **Keyboard shortcuts**, **Appearance**, **Library**, **Plugins**, **Server**, and **Advanced**. On Windows, on Linux, and in a browser, **About Hew** sits at the bottom of the list as well. The pages hold the same settings everywhere, so a path such as **Settings ▸ Units** means the same thing on every computer.

## Getting around

**On Windows, on Linux, and in a browser**, Settings takes over the window. The pages are listed down the left side, and the title above the page shows where you are. In a narrower window the list shrinks to a strip of icons, and in a narrow one it moves behind the **☰** button.

- **Search.** Type in **Search settings…** at the top of the list, or press `Ctrl+F` or `Ctrl+E` to jump there (`⌘F` or `⌘E` in a browser on a Mac). Search finds settings by name, by description, and by the choices they offer, and it finds shortcut commands by name or by their current keys. Pick a result and Hew opens the page and highlights the setting.
- **Reset.** Change a setting and a small reset button appears beside it. Click it to put the setting back to its default. Settings with no single default don't get one: Measurement system and Length format depend on your region, and the Library folder, the server, and automatic updates are choices only you can make.
- **Leave.** The back arrow at the top of the list returns to your model from any page. So does `Esc`, one step at a time. It closes an open list or menu, then dismisses a shortcut conflict message, clears a search, and goes up from a shortcut category, and with nothing left to step out of it closes Settings. In a browser, the Back button closes Settings too.
- **Keyboard.** `Tab` moves between the back arrow, the search box, the list of pages, and the settings. In the list of pages, `↑` and `↓` move and `Enter` opens a page; `→` jumps across to its settings. `F6` hops between the three areas. `↓` from the search box goes to the first result. On a dropdown, `↓` opens the list. `Page Up` and `Page Down` scroll the page, and `Alt+←` goes back one level.

While Settings is open, the keyboard belongs to it. Tool keys and command shortcuts such as `Ctrl+Z` and `Ctrl+V` do nothing, so you can't change a model you can't see. Three shortcuts still work: Command Palette, Close Window, and Settings itself, which closes the page. Run a command from the palette, or drop a file on the window, and Settings closes first.

**On a Mac**, the desktop app opens Settings in a window of its own with the pages as tabs across the top, and your model stays in view behind it. Each tab shows the same settings as the page does elsewhere, and a changed setting gets the same reset button. The window is as tall as the open tab needs. It grows and shrinks from its bottom edge as you change tabs, stops at the bottom of the Hew window, and scrolls when a tab needs more room than that. You can't resize it by hand. With a tab focused, `←` and `→` move between the tabs. `⌘W` closes the window; `Esc` does not. There is no search box and no About Hew tab: **Hew ▸ About Hew** opens a small window of its own ([About Hew](#about-hew)). Hew in a browser on a Mac looks like it does on Windows.

## General

**Language** lists every language Hew ships in. **System default** follows your operating system's language when Hew is available in it, and English otherwise.

**Show the welcome screen at startup** is on by default. The welcome screen appears when Hew starts without a file, and its own **Show on startup** checkbox is the same setting.

Under **Updates**, **Automatically download and install updates** appears where Hew can update itself. [Updating Hew](#updating-hew) covers it.

## Units

Choose a **Measurement system** (Metric or Imperial) and a **Length format**:

- Metric: **Meters**, **Centimeters**, or **Millimeters**
- Imperial: **Architectural** (`5' 3-1/8"`), **Fractional inches** (`60-1/8"`), or **Decimal inches** (`60.125"`)

This controls how every length is displayed and how bare typed numbers are interpreted. Geometry itself is always stored in meters, so switching formats never changes your model, and you can always type any unit explicitly regardless of the display setting ([full input reference](/learn/measurement-and-guides/)). The welcome screen offers the same choice as a single flat dropdown; both set the same persisted default.

**How lengths read** at the top of the page shows three sample lengths, a shelf width, a door height, and a plywood thickness, written the way Hew will write them. The samples change as you change the settings below them.

### Decimal mark

**Decimal mark** is Automatic, Period, or Comma. It sets the mark Hew writes in every length, area, and angle it shows: `2.5 m` or `2,5 m`. Automatic follows Hew's language, not your computer's region: German and Russian give Comma, and English, Arabic, and Japanese give Period. The row shows which one Automatic picked.

You can type either mark in any setting. What changes with Comma is how you type a list: the values are separated by a semicolon, so a 3 by 4 rectangle is `3;4` ([typed-input rules](/learn/measurement-and-guides/#typed-input-in-full)). Changing the setting while you are partway through a tool cancels that step, as `Esc` does.

The setting is kept on this computer. Plugins write numbers the way Hew's language does, whatever you choose here.

### Precision

**Precision** sets how far a length is rounded. Each format remembers its own choice, and the list changes when you change the Length format. The defaults are the rounding Hew has always used: Meters 3 decimals, Centimeters 2, Millimeters 1, Decimal inches 3, and the nearest 1/16" for Architectural and Fractional inches. The reset button puts back the default for the format you are using and leaves the other formats alone.

- **Exact** shows the digits the value needs and no more: `0.5 m`, `5' 3-1/8"`, `9.399 mm`. A length that never ends stops at a sensible limit, so a third of a meter reads `0.333333 m`. In imperial, Exact uses the smallest fraction down to 1/64" that is exactly right, and switches to decimal inches (`1' 2.3333"`) when no fraction is.
- Meters, Centimeters, Millimeters, and Decimal inches round to a number of decimals, from **Whole** (0) up to 6 decimals.
- Architectural and Fractional inches round to the nearest 1', 1", 1/2", 1/4", 1/8", 1/16", 1/32", or 1/64". The 1' choice rounds to the nearest 12".
- When rounding changed the value, the readout starts with `~` (`~0.33 m`, `~3/16"`, `~1' 2-1/8"`). A value that already sits on the grid shows no `~`.

Precision applies to every length Hew shows, including the measurement box, the Tape Measure, Object Info, and dimension text (a dimension whose text you typed over keeps your text). You can type a value with or without the leading `~`. When Hew saves a SketchUp file, it leaves the `~` out.

## View

The View page is about how the viewport feels.

- **Zoom wheel speed** is a five-stop slider from Slow to Fast. It scales how far one turn of the mouse wheel moves the camera; the middle stop is the usual speed.
- **Coast after a drag** is off by default. Turn it on and orbit and pan glide to a stop when you let go. Off, the camera stops the moment you release.
- **Animate view changes** is on by default. The view die, the Home view, and Scenes turn into place. Turn it off and they jump. It wins over **View ▸ Scenes ▸ Scene Transitions**: with it off, Scenes always snap. Coast after a drag has no say over Scenes.
- These two used to be one switch, **Smooth camera moves**. If you had turned that off, both start off. If you had turned it off and back on, both start on. If you never changed it, coasting starts off and animation starts on. After that, each keeps what you set.
- **Pan with the right mouse button** is off by default. Off, holding the right button flies. On, a right-button drag pans, `Shift` makes it orbit, and Fly starts from **Camera ▸ Fly** or the command palette. See [Pan with the right button](/learn/viewing/#pan-with-the-right-button).
- **Trackpad navigation** is off by default. On, a two-finger scroll orbits, `Shift` plus scroll pans, and `Ctrl` plus scroll zooms. A mouse wheel orbits too. See [On a trackpad](/learn/viewing/#on-a-trackpad).
- **Show tool hints** controls the small labels that follow the pointer, like Endpoint or On Edge. The hint line in the status bar stays either way.
- **Show tool pointer** controls the cursor that is shaped like your current tool; turn it off and you get the plain arrow.
- **Measurements box position** puts the box that shows the number you are typing in the **Bottom right** (the default) or **Top right** of the viewport. The fly speed readout moves with it.

[Shop Mode](/learn/hew-on-your-phone/) follows the same camera settings and has no switches for them, so on a phone an orbit stops when your finger lifts.

## Editing

**Copies are linked** is on by default. A copy made with Move, Rotate, Paste, or an array shares its shape with the original, so editing one changes all of them ([Linked copies](/learn/groups-and-components/#linked-copies)). Turn it off and copies come out independent; you can still ask for a linked copy each time (the second tap of the copy key in Move and Rotate, or **Edit ▸ Paste linked**). Either way the copy key cycles Copy, the other kind of copy, and back to moving. The choice is yours alone and isn't saved in the file.

**Tell me when a change reaches linked copies** is on by default. When a rename or a paint lands on every copy, or a shape edit changes a copy of a different size, Hew says so and offers a button that takes it back ([Linked copies](/learn/groups-and-components/#linked-copies)). Each of the three messages shows three times and then stays quiet. Turn the switch off to stop them now. Turn it back on and the count starts over. This choice is also yours alone and isn't saved in the file.

## Keyboard shortcuts

Every tool and command is listed here with its keys, and you can change any of them or give a key to a command that has none. [Changing shortcuts](/learn/keyboard-shortcuts/#changing-shortcuts) has the steps.

## 3D Mouse

This page shows in the Windows and Linux apps, which read a 3Dconnexion SpaceMouse or a device compatible with it. [With a 3D mouse](/learn/viewing/#with-a-3d-mouse) says how the view moves.

- **Lock horizon** is on by default. The view stays level: twisting the cap turns the view about the vertical, rolling it does nothing, and a tilt stops just short of straight up and straight down. Turn it off and every motion of the cap moves the view the same way, roll included.
- **Show pivot** is on by default. A blue ball marks the point the view turns about while the view moves.
- **Show crosshair** is on by default. A crosshair marks the middle of the view, which is where Hew looks for the pivot.
- **Axes** has a card for each of the cap's six motions: left and right, forward and back, up and down, tilt, roll, and spin. The switch turns the motion off. **Reverse** swaps its direction, and **Sensitivity** makes it slower or faster, from ×0.1 to ×4.0. A reset button shows on a card you have changed.
- **Buttons** gives the device's buttons a command each. Choose **Add a button**, press the button on the device, then pick its command from the list: any tool or command that can have a keyboard shortcut. The ✕ removes a button. A button does nothing while you type in a text field or while a dialog is open.

If the page says no 3D mouse was found: on Windows, check that the device is plugged in. On Linux, Hew reads the device through [spacenavd](https://github.com/FreeSpacenav/spacenavd), so check that it is installed and running.

## Appearance

**App theme** starts on **Use system setting**, which follows your operating system's light or dark appearance as it changes. Pick **Light** or **Dark** to override.

## Library

**Library folder** shows where your Library is kept, and **Change…** picks a different one. [The Library](/learn/library/) explains what the folder holds and what a browser offers in its place.

**Check the Library for newer parts** is on by default. When a part you inserted from the Library has a newer version there, Hew says so under the menu bar and changes nothing until you choose to update. With it off, Hew still checks when you open the Components panel or the Library, or save a part to the Library.

**Check for new and changed items** is on by default. Hew checks your Library sources when you open the Library, and the plugin list when you open Plugins and, if you have a plugin from the list, when Hew starts. With it off, Hew checks only when you press **Refresh**.

The **Sources** card opens the Library, where sources are added and removed. On Windows, on Linux, and in a browser, Settings closes first. On a Mac the Settings window stays open.

## Plugins

**Settings ▸ Plugins** lists the plugins you have installed, each with a switch that turns it on or off. **Manage plugins…** opens the Plugins side of the Library, where plugins are installed, updated, and removed; on Windows, on Linux, and in a browser it closes Settings first, and on a Mac the Settings window stays open. When an update is waiting, the page says so.

**Developer mode**, in the desktop app, runs a plugin straight from the folder it is being written in. Turn it on only if you write plugins. See [Plugins](/learn/plugins/).

To stop Hew checking the plugin list on its own, turn off **Check for new and changed items** under [Library](#library).

## Server

The Server page chooses where **Open on Phone** sends a model. In a browser there is nothing to set: Hew uses the server the page was loaded from, and the page says so.

In the desktop app, **Hew cloud** is the default. **Self-hosted** takes the **Address** of a server you run yourself, plus an optional **Upload key** if that server requires one. **Test connection** confirms the address answers as a Hew relay before you rely on it, and the QR code you get from File ▸ Open on Phone… then points at that server, never at app.hew3d.com. What your phone has to do differently, and how to stand up a server, is covered in [Using your own server](/learn/hew-on-your-phone/#using-your-own-server).

## Advanced

**Debug mode** turns on deeper diagnostics for chasing a problem or helping report one:

- A rolling **diagnostic log**. On the desktop it's written to the app's log directory as `diagnostic.log`; on the web, **Download Diagnostic Log…** on the same page saves it.
- **Input recording**, capturing low-level interaction events.
- Kernel **torture mode**, extra internal validation after every operation. Noticeably slower; leave it off for normal modeling.

## About Hew

**About Hew** shows the Hew icon and the version you are running. On Windows, on Linux, and in a browser it is the last page of Settings. On a Mac it is a small window of its own, opened with **Hew ▸ About Hew**.

**Hew Help** opens this guide, **Release notes** opens the list of releases, and **Website** opens hew3d.com, each in your browser. **Report Bug** and **Sent Reports** open the dialogs described under [Reporting a bug](#reporting-a-bug). On Windows, on Linux, and in a browser, Settings closes first. On a Mac the Hew window comes forward with the dialog, and About Hew stays open behind it.

On a Mac, a number beside **Sent Reports** counts the reports that have news. It is the number **Help ▸ Sent Reports** shows.

## Updating Hew

Hew checks for a new version when it starts, and **Check for Updates…** checks whenever you ask: it's in the **Hew** menu on a Mac, right under About Hew, and in the **Help** menu on Windows and Linux. On Windows and Linux, **Settings ▸ General** also shows the version you have, with a **Check for updates** button that does the same thing. When there is one, an update window opens with what's new in it. **Install Update** downloads it and shows a progress bar; when it finishes, **Restart Now** opens the new version, or **Later** keeps working in this one. On Windows the installer has to close Hew, so the download ends with **Install and Restart** instead. Either way, Hew first closes your open windows one at a time and asks about any unsaved changes, just as closing them yourself would. **Cancel** keeps that window open, and the update waits until you're ready. **Remind Me Later** asks again tomorrow, and closing the window does the same. **Skip This Version** stays quiet until the next version comes out. **All release notes** opens the full list on the Hew releases page.

Some installs can't update themselves. A Flatpak, Arch, or Gentoo copy shows the command that updates it, with a **Copy Command** button, and **Update Help** explains the steps. A `.deb` or `.rpm` install asks for your password to install the update. [Updating Hew on Linux](/download/update-help/) covers each one.

Where Hew can update itself without a password (the Mac app, the Windows installer, and the AppImage), the window has **Automatically download and install updates in the future**. The same switch is in **Settings ▸ General**, under **Updates**. Other copies don't show it, since they can't update themselves. With it on, Hew downloads a new version when it starts and then shows a bar at the top of the window: on a Mac or an AppImage, "Hew 1.6.0 is installed and will open the next time you start Hew" with **Restart Now**; on Windows, "Hew 1.6.0 is ready to install. Hew will close and reopen." with **Install and Restart**. **What's New** shows the release notes. Hew never restarts on its own, and never installs a version you skipped.

## Reporting a bug

**Help ▸ Report Bug…** opens a dialog with a description field and a checklist of what it can include: your app version and system details, the session's recorded steps, the files the session took in, your current model, and the recent diagnostic log. Raw input events are listed too, but only when Debug Mode is on. Each row shows its size, and a **Show** link next to it previews exactly what would be sent. Untick anything you'd rather leave out. Recorded steps and the model carry your model's geometry, and imported files are the originals byte for byte: files you imported or opened, such as a `.skp`, and textures and library items you added. If a file wouldn't open or import, a **File that didn't open** row offers that file too, so the developer can open it and see what went wrong. Untick all of these to send only your description, system details, and the log.

**Send report** compresses the report and submits it privately to the Hew developer; nothing is posted publicly. The dialog shows how large the upload will be. Past 1 GB compressed it leaves out the model file, then imported files, then the file that didn't open, and marks each one; **Save to file…** always keeps everything you ticked. You get back a short report ID. From there you can optionally open a public GitHub issue too, prefilled with your description, version, and that ID, but never with any attachment. See [what a report contains and how long it's kept](/privacy/bug-reports/).

With **Let me know what happens with this report** ticked (it is on by default, and Hew remembers your choice), Hew keeps a private key for the report on this computer and checks for a reply when it starts. When the developer answers, a dismissible bar appears at the top of the window, and **Help ▸ Sent Reports…** lists the report with its status and the conversation. There you can reply in plain text, up to 4,000 characters per reply and 20 replies a day per report. **Attach a file…** sends a file to the developer as a follow-up; if a file failed to open in this session, a one-click button attaches that file instead. **Check now** looks for news straight away, and **Forget this report** stops following it. The report itself stays with the developer. No account or email address is needed. See [what is stored and when Hew checks](/privacy/bug-reports/#following-a-report).

If Hew stops on its error screen, click **Report this crash** there instead — it opens the same dialog, already carrying the steps that led to the crash (the model itself isn't available after a crash). A self-hosted web build, or a plain local dev build, has nowhere to send a report to; there the dialog explains that and offers **Save to file…** instead, so you can attach the file to a GitHub issue by hand.

Hew's kernel is deterministic, so a captured session usually reproduces a bug exactly. Reports with recorded steps attached tend to get fixed fast.
