# Distant trees and shadows (known issue, parked 2026-11-30)

Reported 2026-11-30: some trees only appear when the player is near (breaks
immersion), shadows only show near the player, and some trees flicker.

## First look (capture frame 4572, at the beach)

`frame-N-indirect.txt` (see [[Debug switches]]) counts what each GPU-driven
draw really ran:

- Tree impostors (`VS_OctaVsplitWind` 4e35b816 + `PS_OctaVsplit`): 21 of 24
  draws with 0 instances.
- Tree shadows into the 1024x4096 shadow atlas (`VS_OctaVsplitWindOrtho`
  5d627391): 121 of 140 empty.
- Shadow cascades of alpha-tested geometry
  (`MS_VS_CascadeShadows_drawTexture` 8ded0d53, 656fdcac): 67 of 70 and 33
  of 35 at 0 mesh groups.
- Foliage props (`MS_VS_PropFoliageDeferred` adc5c689): 35 of 63 at 0.

Their counts are written on the GPU by cull passes (`CS_Tree_BatchCull`
55679a05, `CS_Tree_BatchCull_ImposterOnly` 89d08e56, the meshlet culls).
Some zeros are legitimate (out of view); a capture facing a tree line that
is missing is needed to tell.

Same family as [[Black sand]]: GPU-driven geometry that ends up with no
work.

## Log

- **2026-11-30** Idea: the launcher's timing modes (`VICTORY_THIN`, relay,
  joins, card steps, upload ahead, ...) change when lists run; with title
  memory in place, the CPU may rewrite next frame's cull inputs before our
  deferred GPU work reads them (would also explain flicker). Test: all of
  them off (`target/play-keep.ps1`). Result: **same as before** (the
  owner's look; the capture ended in a device removal, see `e6dc69e`).
  Not the timing modes.
- **2026-11-30** Capture of a "ghost" tree (frame 4049): the tree is
  dithered half-transparent mid **fade-in** near the player. Impostor draws
  are not all empty: `VS_OctaVsplitWind` 53 of 90 drew, its shadow
  `VS_OctaVsplitWindOrtho` 44 of 131, `MS_VS_OctaSLODWind` 33 of 63. So
  the tree cull hands them work. Lead: impostors drawn but invisible (the
  atlas they sample, picked from the heap by index, empty or unmade on the
  host: alpha 0, discarded, shadow too). The ops listing shows only a
  256x256 f83 at `s1+64` for `PS_OctaVsplit` 659fe9ca. Next: a capture with
  `VICTORY_LIST_SLOTS=659fe9cae59dbd88,4a399c417a239bc8,59b1ba494f18c894,7115e46a79c78f98`
  (the impostor pixel shaders) to see the atlas slots' state.
- **2026-11-30** That capture (frame 3148): the impostor shaders' table
  entry `table:s1+64` names one 256x256 BC5 placed texture (memory
  0xb45e14000, uploaded, fully mapped) through transient table slots the
  title rewrites per draw (540651, 540600, 540583 ...). On the host those
  slots show **null** (most) or a stray null UAV (`Unordered(0, ...)`),
  after `table_entry` made them for the draw, so the impostor samples
  zeros. Suspects: `mirror`'s hold-back rules for ring slots
  (`VICTORY_SHOW_AFTER`, `VICTORY_SHOW_NEW_LATER`, `VICTORY_KEEP_VIEWS`,
  `VICTORY_KEEP_SHOWN`). Test: all four off. Result: **still ghosts**;
  capture frame 2773: the slots still show null (208) or views of other
  records (constant buffers, other textures, UAVs). So the draw's
  `mirror(index, handle, true)` does not make them. Suspects: `mirror`'s
  quick path (returns at once when `quick[index]` equals the record's key,
  `VICTORY_QUICK_MIRROR`), or renderer port 2 (`VICTORY_PORT_DESCRIPTORS`,
  slots made from the title's stores). Test: both off. Result: **still
  ghosts**, slots still null (frame 3663).
- **2026-11-30 correction:** the null heap slots were a misreading. The
  impostor shader's table `s1` also holds constant buffers (`s1+80`,
  `s1+88`), and a table with a CBV is made afresh for each draw in dynamic
  slots (`State::tables`, `needs_snapshot`/`has_cbv`); the draw reads that
  copy, not the heap slot the `~slot` line describes. So null there is
  expected, and the last two tests (hold-back rules, quick path + port 2)
  tested nothing relevant. The listing does not show the dynamic copy.

## Where it stands

Unknown. What the impostors really sample is not visible in the listing
yet. Other readings to check: the ghost is the game's own dithered LOD
cross-fade (TAA blends it), and the real faults are *where* it happens
(near the player, so the LOD distances are short) and that it toggles
(flicker): an LOD decision that flips between frames, e.g. one the CPU
takes from GPU results (in title memory) that arrive late or never.

## Captures kept for later (2026-11-30)

The owner's F9 captures of one drive, moved to `%LOCALAPPDATA%\victory\captures-2026-11-30-bridge` (outside the
repo; 3,887 files, 910 MB): each set is three frames, with the frame, its
targets, `frame-N-ops.txt` and `frame-N-indirect.txt`.

- 4141-4143: a street inland, near ground fine (a reference).
- 5468-5470: driving along the shore: black sand by the water, trees half
  drawn at the edge.
- 10628-10630: on a bridge, the next zone looks right from afar.
- 10873-10875: arriving in that zone: trees flicker, black sand.
- 8192: an automatic capture of the same run.

Comparing 10628-10630 (from afar) with 10873-10875 (arrived) in the
`indirect` listings shows which GPU-driven draws lose their work as the
zone becomes near.
