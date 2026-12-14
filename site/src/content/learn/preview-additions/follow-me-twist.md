---
title: "Follow Me twist and end scale: passages for other chapters"
description: "Text held back from other chapters until Follow Me twist and end scale graduates from Preview."
order: 105
preview: [follow-me-twist]
---
This page is not published. It holds the text that describes Follow Me twist and end scale, taken out of the chapters named below so that the published guide describes exactly what a production build has. When the feature graduates, move each section into the place it names and delete this page. Each section is the exact text to paste, between the fences.

## Section 1

Chapter **Follow Me**: a whole section, placed between **Closed paths** and **Spheres and other poles**.

~~~markdown
## Twist and end scale

On an **open** path, Follow Me can turn the profile as it travels and grow or shrink it toward the far end, for a twisted bar, a fan blade, or a tapered horn. Before you finish the sweep, type a value and press `Enter`:

- `30deg` twists the profile 30° over the whole path (`30d` and `30°` work too). A bare `30` is a length, for a partial sweep.
- `40%` makes the profile 40% of its size at the far end.
- `8s` sets how many slices the sweep uses between corners. Hew picks a sensible number on its own.

You can type these at the profile step, where the status bar reminds you of them, or while you drag a partial sweep. The status bar shows what's set, such as "(Twist 30° · End 40%)". The settings reset for each sweep, and typing a new value right after you finish redoes the sweep. A value typed after you click, undo, or change the model some other way shows in red with "Follow Me already finished. Click to start again." A loop can't twist and still meet itself, so a full sweep of a closed path with a twist or end scale says "Twist and end scale need an open path." A partial sweep of a loop is fine.
~~~
