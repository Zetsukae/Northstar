# Distant trees and shadows (open)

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
  them off (`target/play-keep.ps1`).
