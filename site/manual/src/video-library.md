# The Video Library

The **Video Library** tab (Ctrl+2) shows the video clips on your disks, with three screenshots each, and lets you
tag them. It works without Resolume.

## Setting it up

1. Install ffmpeg once: `winget install Gyan.FFmpeg` in a terminal (or download it and set its path under
   **Change ffmpeg…** in the tab).
2. Paste the path of a folder with clips into the box under **Library folders** (in Explorer: Shift+right-click
   the folder → *Copy as path*) and click **Add**. Add as many folders as you like; a folder inside another one
   isn't needed.

The app looks through the folder and all its subfolders for `.mov` and `.mp4` files and takes three screenshots of
each, at ¼, ½ and ¾ of its length. This runs in the background at low priority, about 5 clips a second; the
progress is shown under **Stop**. Stop it any time: **Scan** carries on later.

Each start of the app, and each **Scan**, looks for new, changed, moved and deleted clips:
- a clip moved to another folder of the library keeps its tags;
- a clip that's gone is kept as **missing** with its tags (shown under *Missing* in the folder list), until you
  click **Remove missing**;
- removing a library folder keeps its clips as missing too: add it again and they're back.

A clip that ffmpeg can't read is marked **failed**; **Retry failed** tries again.

## Finding clips

- **Folders** on the left: a folder shows its clips and those of its subfolders.
- **Search** (Ctrl+F): clips whose file name contains every word you type, e.g. `grid`.
- The filters: length, size (4K, 1080p, 720p, portrait), codec, alpha, status, rating; **Sort** by folder, name,
  length or rating.
- **Tags** on the left: click a tag to show only clips with it (several: *all of* or *any of*), Alt+click to hide
  clips with it.
- Move the mouse across a card to see its three screenshots.

## Tagging

Select clips: click, Ctrl+click, Shift+click, Ctrl+A, or drag a frame on the empty grid. Type tags on the right,
with commas between them, and press Enter. A tag may have a group before a colon (`content:eyes`, `mood:dark`).
With several clips selected, a tag that only some of them have shows how many (e.g. `2/3`): click it to give it to
all. **×** removes a tag from the selected clips.

Tags are stored in lower case. Hover over a tag on the left for ✎ (rename; renaming into an existing tag merges
them) and × (remove from every clip). Mark clips **Done** when you've tagged them, give them stars, and write
notes.

## Into Resolume

In the desktop app, drag cards from the grid onto a slot in Resolume, like files from Explorer. Several selected
clips go together. In a browser this isn't possible; use **Copy path** or **Show in Explorer**.

## Where it's stored

`%APPDATA%\clip-sequencer\video-library\`: `library.db` (folders, clips, tags) and `thumbs\` (the screenshots,
about 90 KB per clip). The clips themselves stay where they are.
