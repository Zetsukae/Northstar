# Water scramble (open)

Characters and other animated bodies tear, flicker or scramble whenever
water is in view. Earlier findings (project memory, before this vault):

- The water's screen-space ray pre-pass (`CS_RayPrePass_Water_SSR`) is the
  trigger: with it left out (`VICTORY_WATER_RAYS` off, the launcher's
  "Water reflections"), or with every store of it left out, bodies are
  whole (`pipeline.rs` `water_rays_off`, bisected with
  `VICTORY_SKIP_PIPELINES` and `VICTORY_DROP_AT`). Any one group of its
  stores brings the tearing back: the fault lies in what its rays set
  going, not found.
- With the extra compute programs (`VICTORY_FSPX`), the depth pyramid
  builder 200fd0d1f05b064a scrambled skin the same way, also only with
  water on screen; its translation was checked equal to hardware.

## 2026-11-30: only below 4K

The owner: **the scramble shows at 1K and 2K output (`VICTORY_OUTPUT`
1920x1080, 2560x1440) and not at 4K.** At 4K output the Series X profile
renders at 2560x1440; at lower outputs its internal sizes are odd ones
(a 1706x960 depth target was seen in captures), not multiples of 8, 16 or
64. Lead: something that assumes whole tiles or aligned sizes (row
pitch, tiling or copy-back of a screen-sized texture, a dispatch's group
count, a pyramid level's size rounding) misaddresses texels at those
sizes. The water's ray pass reads screen-sized depth and the pyramid.

Next: an F9 capture at 2560x1440 output with water and the scramble on
screen, and one at 4K of the same place; compare the screen-sized
targets' sizes and the ray pass's and pyramid's dispatch sizes.

Related: [[Distant trees and shadows]] (the same depth pyramid feeds the
culling), [[Debug switches]].
