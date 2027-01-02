# The Video Library

The **Video Library** tab (Ctrl+2) shows the video clips on your disks, with screenshots of each, and lets you
tag them. It works without Resolume.

## Setting it up

1. Install ffmpeg once: `winget install Gyan.FFmpeg` in a terminal (or download it and set its path under
   **Change ffmpeg…** in the tab).
2. Under **Library folders**, click **Browse…** and choose a folder with clips. Or paste its path into the box (in
   Explorer: Shift+right-click the folder → *Copy as path*) and click **Add**; in a browser this is the only way. Add as many folders as you like; a folder inside another one
   isn't needed.

The app looks through the folder and all its subfolders for `.mov` and `.mp4` files and takes screenshots of
each, normally three, at ¼, ½ and ¾ of its length. This runs in the background at low priority, about 5 clips a second; the
progress is shown under **Stop**. Stop it any time: **Scan** carries on later.

Each start of the app, and each **Scan**, looks for new, changed, moved and deleted clips:
- a clip moved to another folder of the library keeps its tags;
- a clip that's gone is kept as **missing** with its tags (shown under *Missing* in the folder list), until you
  click **Remove missing**;
- removing a library folder keeps its clips as missing too: add it again and they're back.

A clip that ffmpeg can't read is marked **failed**; **Retry failed** tries again.

**Preferences → Video Library** has two settings for this:
- **Preview pictures per clip** (1 to 12): more pictures show more of a clip when you move the mouse across it, but
  take longer to make and need more disk space. A new number applies at once; each clip keeps its old pictures until
  the new ones are ready.
- **Re-index all clips** reads every clip again and makes new pictures. Tags, status, ratings and notes stay.

## Finding clips

- **Folders** on the left: a folder shows its clips and those of its subfolders.
- **Search** (Ctrl+F): clips whose file name contains every word you type, e.g. `grid`.
- The filters: length, size (4K, 1080p, 720p, portrait), codec, alpha, status, rating; **Sort** by folder, name,
  length or rating.
- **Tags** on the left: click a tag to show only clips with it (several: *all of* or *any of*), Alt+click to hide
  clips with it. Click a selected tag again (or its ×) to stop filtering by it. While you filter, the numbers
  count the clips shown: pick one tag and the others show how many of those clips also have them; tags none of
  them have are greyed out. Deleting a tag (🗑) asks first.
- Move the mouse across a card to see its screenshots.

## Tagging

Select clips: click, Ctrl+click, Shift+click, Ctrl+A, or drag a frame on the empty grid. Type tags on the right,
with commas between them, and press Enter. A tag may have a group before a colon (`content:eyes`, `mood:dark`).
With several clips selected, a tag that only some of them have shows how many (e.g. `2/3`): click it to give it to
all. **×** removes a tag from the selected clips.

Tags are stored in lower case. Hover over a tag on the left for ✎ (rename; renaming into an existing tag merges
them) and × (remove from every clip). Mark clips **Done** when you've tagged them, give them stars, and write
notes.

### Tags from names

**From names…** (next to *Tags* on the left) suggests tags from the file and folder names:

- **Artists**: Artlist files are named `…_By_<artist>_Artlist_…`, so each gets `artist:<name>`, and a folder named
  like an artist (`thomas_gellert`) gives its clips the same tag.
- **Sources**: `source:artlist`, and `source:resolume` for the packs under `3_Resolume Buy`.
- **Packs**: `pack:<name>` for each Resolume pack.
- **Words** from the titles and the other folder names (`glitch`, `neon`, `tunnel`); plurals are merged and filler
  words left out.

Tick the ones you want (**all** / **none** per group, a filter at the top) and click **Apply**. At first all
artists, sources and packs are ticked, and the words found in at least 10 clips. Your choice is kept: new clips
get the chosen tags after each scan, and tags that turn up later are marked *new* the next time you open it.
Tags you added or removed by hand stay as they are.

## Making a clip loop

**Make loop…** in the clip panel (or **Make loops…** with several clips selected) makes a new clip that loops
without a jump: the end of the clip is crossfaded into its beginning. Choose the overlap (2.5 s to start with; the
app remembers it); it can be at most half of the clip, and the loop gets shorter by it. The dialog shows each clip's
new length and warns when a clip probably loops already, has sound (it is dropped) or has transparency (such clips
can't be made: DXV from ffmpeg has no alpha).

The loop is a new DXV file next to the original, named `<name>_loop_<seconds>_seconds.mov`; the original stays as
it is and no file is ever overwritten. The clips are made one after another in the background; the clip panel
shows progress and a Cancel button. The new clips are selected when they are done and get the original's tags plus
`auto-loop`. It needs an ffmpeg that can write DXV (a current one from `winget install Gyan.FFmpeg`).

## Into Resolume

In the desktop app, drag cards from the grid onto a slot in Resolume, like files from Explorer. Several selected
clips go together. In a browser this isn't possible; use **Copy path** or **Show in Explorer**.

## Where it's stored

`%APPDATA%\clip-sequencer\video-library\`: `library.db` (folders, clips, tags) and `thumbs\` (the screenshots,
about 90 KB per clip). The clips themselves stay where they are.
