---
title: "Keyboard shortcuts"
description: "Every default shortcut on one page, including the modifier keys that change what a tool does mid-gesture."
order: 23
---

Tool shortcuts are plain letters, the same on every platform, matching SketchUp's defaults wherever SketchUp has one. Command shortcuts use `⌘` on macOS and `Ctrl` on Windows, Linux, and the web. Every key on this page is a default: you can change any of them, or give a key to a command that has none, in **Settings ▸ Keyboard shortcuts** (see [Changing shortcuts](#changing-shortcuts) below).

## Tools

| Tool | Key |
|---|---|
| Select | `Space` |
| Line | `L` |
| Rectangle | `R` |
| Circle | `C` |
| Polygon | — |
| Arc | `A` |
| Push/Pull | `P` |
| Offset | `F` |
| Move | `M` |
| Rotate | `Q` |
| Scale | `S` |
| Eraser | `E` |
| Flip | — |
| Tape Measure | `T` |
| Paint | `B` |
| Orbit | `O` |
| Pan | `H` |
| Zoom | `Z` |

Polygon, Flip, Follow Me, Dimension, Protractor, Slice, Section Plane, and Edit Vertex have no default key, same as in SketchUp — reach them via the Draw/Tools menu or the command palette, or give them one in Settings ▸ Keyboard shortcuts. On the macOS desktop app the tools also answer to SketchUp for Mac's `⌘`-combinations (`⌘K` Rectangle, `⌘D` Tape Measure, `⌘B` Orbit, …); those work too, but the letters above are the ones worth learning.

## Commands

| Command | macOS | Windows / Linux / web |
|---|---|---|
| Command palette | `⌘/` | `Ctrl+/` |
| New | `⌘N` | `Ctrl+N` |
| Open | `⌘O` | `Ctrl+O` |
| Save | `⌘S` | `Ctrl+S` |
| Save As | `⇧⌘S` | `Ctrl+Shift+S` |
| Print | `⌘P` | `Ctrl+P` |
| Close window | `⌘W` (desktop) | `Ctrl+W` (desktop) |
| Undo | `⌘Z` | `Ctrl+Z` |
| Redo | `⇧⌘Z` | `Ctrl+Shift+Z` or `Ctrl+Y` |
| Select All | `⌘A` | `Ctrl+A` |
| Select None | `⇧⌘A` | `Ctrl+Shift+A` |
| Invert Selection | — | — |
| Cut | `⌘X` | `Ctrl+X` |
| Copy | `⌘C` | `Ctrl+C` |
| Paste | `⌘V` | `Ctrl+V` |
| Paste In Place | `⇧⌘V` | `Ctrl+Shift+V` |
| Delete selection | `Delete` / `⌫` | `Delete` / `Backspace` |
| Rename | `F2` | `F2` |
| Hide | — | — |
| Unhide Last | — | — |
| Unhide All | — | — |
| Hide Rest of Model | — | — |
| Group | `⌘G` | `Ctrl+G` |
| Ungroup | `⇧⌘G` | `Ctrl+Shift+G` |
| Toggle Outliner (Model Info) | `⇧⌘I` | `Ctrl+Shift+I` |
| Toggle Materials | `⇧⌘C` | `Ctrl+Shift+C` |
| Toggle Components | `⇧⌘M` | `Ctrl+Shift+M` |
| Toggle Tags | `⇧⌘T` | `Ctrl+Shift+T` |
| Toggle Object Info | `⇧⌘O` | `Ctrl+Shift+O` |
| Next Scene / Previous Scene | `Page Down` / `Page Up` | `Page Down` / `Page Up` |
| Library | `⇧L` (viewport) / `⇧⌘L` | `Shift+L` (viewport) / `Ctrl+Shift+L` |
| Settings | `⌘,` | `Ctrl+,` |

**Rename** acts on what has the keyboard. With a row focused in the Scenes, Components, Tags, or Materials panel (click the row, or `Tab` to it), `F2` opens that row's name for editing in place. Anywhere else it goes to the name of the one selected thing in Object Info, opening the tray if it was closed; for a component that is Definition Name. It does nothing with no selection, with several things selected, or when the selection is locked or has no name to edit. The Default material can't be renamed, so `F2` on its row acts on the selection. `Esc` abandons a name edit in any of these places and keeps the old name. Rename is in the command palette and has no menu item; from the palette it always acts on the selection. Move it to another key in Settings ▸ Keyboard shortcuts and the panel rows follow.

Hide, Unhide Last, and Unhide All are in the Edit menu, and Hide Rest of Model is in the View menu. None has a key until you give it one ([Organizing your model](/learn/organizing/#hide-and-unhide), [Viewing your model](/learn/viewing/#controlling-what-you-see)).

While a plugin command runs, the shortcuts for commands that change the model do nothing except pulse the notice at the top of the window. Navigation, Settings, and the command palette keep their keys. See [While a plugin runs](/learn/interface/#while-a-plugin-runs).

## Changing shortcuts

Open **Settings ▸ Keyboard shortcuts**. Every tool and command is there with its keys.

The commands are sorted into nine categories: Draw, Modify, Inspect, Camera, File, Edit, View, Window, and Help. Each category is a card that shows how many commands it holds and how many you have changed. Click a card to see its commands, or type in **Search commands…** to list matching commands from every category. The search finds a command by name, the same way the command palette does, and by the keys it has now.

- **Add a key**: click a command to open it, click **Add a shortcut**, and press the key or combination you want. `Esc` cancels.
- **Remove a key**: open the command and click the **×** on that key.
- **A key that is already taken**: Hew says which command uses it and asks before moving it. Choose **Reassign** to move it, **Try Another** to press a different key, or **Cancel** to keep things as they were.
- **Back to the defaults**: a changed command is marked with a dot and gets a **Reset** button when you open it. **Reset all shortcuts** asks first, then puts every key back.

A command with no key reads **No shortcut**. To go back from a category to the nine cards, click the title above the list. The Mac app has a **Back** button there.

From the keyboard, `↑` and `↓` move through the cards and the commands, `Enter` opens one, and `Esc` goes back. `Alt+←` goes back too, except in the Mac app.

A command can have several keys. The first one is the key the menus, the tool rail, and the command palette show. Changes apply at once, in every open window, and are kept for the next launch.

`Esc`, `Enter`, `Tab`, and the arrow keys can't be shortcuts: the tools need them to cancel, commit, and lock an axis. While you type a value into the Measurements box, plain keys go to the value, not to shortcuts. That holds for a value shown in red, too: the number keys that switch tools (`1` to `6` by default) add to it, and switch tools only when nothing is typed.

## During a gesture

These keys change what the *current tool operation* does. Each is covered in more depth in its tool's own chapter:

| Key | Effect |
|---|---|
| `Esc` | Cancel / step back the current gesture; or exit one editing-context level |
| `Enter` | Commit the typed value |
| Type a number/length | Exact value for the current gesture (no input box needed) — also works right after a commit, redoing what you just made at the new value (every draw tool and Push/Pull, Offset, Move, Rotate, Scale). Once another change to the model ends that, a typed number shows in red and `Enter` does nothing (see [Typing exact values](/learn/drawing/#typing-exact-values)) |
| `Shift` | Lock to the dominant axis (Line mid-chain, Move, Tape Measure) · pin the drawing plane under the cursor before the first click (Line, Rectangle, Circle, Polygon, Arc; `Shift` again or `Esc` releases) · lock the axis/plane (Rotate, Protractor, Slice) · pan while orbiting (Orbit tool; can be pressed or released mid-drag, switching orbit and pan back and forth) |
| `→` / `←` / `↑` | Lock to the X / Y / Z axis (Line, Move, Rotate, Protractor, Slice, Tape Measure); `↓` clears |
| `⌘`/`Ctrl` (held) | Measure without dropping a guide (Tape Measure) · with **Coast after a drag** on, a precise, 1:1 orbit or pan with no coasting (Orbit/Pan tools and middle-button orbit); pressing it while the camera is still coasting stops it dead |
| `⌘`/`Ctrl` (tap) | Line, Rectangle, Circle, Polygon, and Arc toggle **Detached**: the shape stays apart from the face or drawing under it (the cursor gains a `+`; stays on until tapped again or the tool changes) · Push/Pull toggles extruding a new object instead of changing the clicked one |
| `Option` (Mac) / `Ctrl` (Windows, Linux) (tap) | Move/Rotate cycles moving/rotating, then a copy (linked by default), then the other kind of copy (independent), then back to moving; the cursor badge reads `+`, `+ independent`, or nothing, and it stays on until tapped again |
| `Option`/`Alt` (press) | Arc cycles how the arc closes: open · pie · segment |
| `3x` or `3/` + `Enter` | Right after a copy commits: multiply it into 3 copies / divide the distance into 3 (Move; `x3` and `/3` work too) |
| `4x,3x` + `Enter` | Right after a copy commits: a grid of 4 copies along the move and 3 along a second direction (an arrow key picks that direction). Type `4x;3x` if your decimal mark is a comma |
| `Shift`-click | Toggle each clicked object in the selection (Select tool); same for a Shift-drag marquee |
| `⌘`/`Option`-click (Mac) · `Ctrl`/`Alt`-click (Windows, Linux) | Add to the selection, never removing (Select tool); same for a marquee drag. On a Mac, `Ctrl`-click is a right-click, so use `⌘` or `Option` there |
| `Shift` + `⌘`/`Option`-click (Mac) · `Shift` + `Ctrl`/`Alt`-click (Windows, Linux) | Subtract from the selection, never adding (Select tool); same for a marquee drag |
| Triple-click | Select a line's whole connected shape (Select tool) |
| `⌘`/`Ctrl`-click | Paint the whole object instead of one face (Paint tool) |
| Double-click | Enter a group/component/object's editing context; end a Line chain |
| `Delete` / `Backspace` | Delete the selection (any tool) |

## Flying

Hold the **right mouse button** in the viewport to fly (see [Viewing your model](/learn/viewing#fly)). These keys mean movement only while the button is held, or while **Camera ▸ Fly** is switched on for a trackpad; the rest of the time they are the tool shortcuts above. With **Pan with the right mouse button** on in Settings ▸ View, a right-button drag pans instead, and Fly starts from **Camera ▸ Fly**.

| Key | Motion |
|---|---|
| `W` / `S` | Forward / back along the view direction |
| `A` / `D` | Strafe left / right |
| `E` / `Q` | Up / down |
| `↑` `↓` `←` `→` | Same as `W` `S` `A` `D` |
| `Shift` (held) | Four times faster |
| Scroll wheel | Faster / slower, for the rest of the session |
| Mouse or trackpad finger (Camera ▸ Fly on) | Look around, no button held |
| Pinch or two-finger scroll (Camera ▸ Fly on) | Faster / slower |
| `Esc` (Camera ▸ Fly on) | Switch Fly off |

## Mouse

| Action | Input |
|---|---|
| Orbit | Middle-button drag. With **Trackpad navigation** on: two-finger scroll, or the mouse wheel |
| Pan | `Shift` + middle-button drag, or the Pan tool (`H`). With **Pan with the right mouse button** on: right-button drag. With **Trackpad navigation** on: `Shift` + scroll |
| Zoom (to cursor) | Scroll wheel. With **Trackpad navigation** on: `Ctrl` + scroll |
| Fly | Hold the right button; `W` `A` `S` `D` move, the mouse looks, the cursor hides until you let go |

**Trackpad navigation** and **Pan with the right mouse button** are in Settings ▸ View, both off by default ([Viewing your model](/learn/viewing/#on-a-trackpad)).
