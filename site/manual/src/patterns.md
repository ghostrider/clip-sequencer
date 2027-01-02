# Patterns

A pattern is a rhythm over several layers. Its blocks are called **A**, **B**, **C** and **D** instead of naming clips,
so the same rhythm works with any clips.

## Banks

A **bank** is four neighbouring slots of a layer in Resolume: bank 1 is columns 1–4, bank 2 is columns 5–8, and so on.
A is the first of the four. Put clips that go together next to each other, and you can change all four at once with
**‹ ›** in the layer's row. Every layer has its own bank; all patterns share it.

**‹ ›** next to **Sync banks** above the rows move every layer of the pattern at once. With **Sync banks** on, all the
pattern's layers stay on the same bank: turning it on puts them on the top layer's bank, and ‹ › in any row moves them
all together.

## Playing

- Click a **pad** to show its pattern in the timeline: nothing that plays changes, so you can edit another pattern
  while one plays.
- **▶** on a pad: the pattern plays from the next bar and loops. Another pad's ▶ takes over on the next bar.
- ▶ on a pad that is still waiting cancels it. **Stop** or Space ends the pattern and clears its layers.
- **Drag** a pad onto another to move it: it goes before or after that pad (left or right half). Ctrl+Z undoes it.
- Change the bank while it plays: each layer goes on with the new clips from its next block.
- **M** and **S** mute or solo a layer. Layers that aren't in the pattern are left alone.

## Starting patterns from Resolume

**Sync PAT** (top of the Patterns tab) creates a layer named **PAT** in Resolume with a clip `¶ <pattern name>` for
every pattern, the same way **Sync SEQ** does for sequences. The clips show the pattern with the "1000A Sequence"
plugin if it is installed. A pad whose pattern has such a clip shows ¶.

- Click a `¶` clip in Resolume: its pattern plays, like its ▶ in the app (from the next bar if another one plays).
- Click another `¶` clip: that pattern takes over on the next bar.
- Clear the PAT layer: the pattern stops.

PAT is a layer of its own, so a sequence on SEQ and a pattern on PAT can both be started from Resolume. The layer's
name and the ¶ are set with `--pat-layer` and `--pat-prefix`.

## Layers

Patterns find their layers by **name**. Give your layers the same names in every composition, and your patterns work in
all of them. The list at the start of a row chooses its layer, also while the pattern plays. A layer that isn't in the
composition is marked as missing; the other rows still play.

The first time, choose the layers for pictures, overlay and effects and click **Add the starter patterns**: eight
patterns to begin with.

## Editing

The timeline is the one of the Sequencer: drag block edges,
move blocks, Alt-drag to copy. Differences:

- Drag A–D from the bank into the timeline. Or click one: the selected block gets it; with none selected, a beat of it
  goes to the end.
- Ctrl+V pastes after the selected block, in any row or pattern.
- **Length** is 1, 2, 4, 8 or 16 bars. Longer repeats the rhythm; shorter keeps what lies beyond, greyed out. A row
  that is shorter than the pattern ends with a rest.
- The list under the layer's name is the transition of its blocks. A single block can have its own (select it).

Changes apply while the pattern plays; a new length from the next round.

## Opacity curve

Every block can fade its clip in or out with its own **opacity curve**. Click **Opacity** at the top left of the
timeline: an orange strip appears under every block, flat at 100 % (dashed) until you change it. Drag a point down
to fade that block's clip (the inner points also move sideways), double-click the strip to add a point, double-click
a point to remove it. The curve is stretched to the block's length and belongs to that step only; copy and paste
take it along. It sets the clip's own opacity, so the layer fader stays yours. When a clip stops, it gets its
opacity from before back. **Remove curve** in the step inspector makes the block flat again. The curves play
whether the strips are shown or not. It works the same in the Sequencer.

**Pads** whose rows point to a layer the composition doesn't have show ⚠ and the missing layer names; those rows
don't play. Rename a layer in Resolume and the patterns' rows on it follow the new name.

**To sequence** copies the pattern, with the clips now in its banks, to the Sequencer. The pattern stays as it is.
