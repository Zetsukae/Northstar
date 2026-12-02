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

## Popping while driving (reported 2026-11-30)

After the prelude pool (smoother): objects vanish and come back right
after while driving. Lead: the occlusion test of the meshlet cull
(`CS_BatchCullBatchCSMeshlets`, 9856 bytes, `v_cmpx_gt_f32` at 0x87c)
reads a depth pyramid that may be a frame older on the host than on the
console, so what just came out from behind something is culled for a
frame. Test: `VICTORY_KEEP_AT=9856:87c` (occlusion off, frustum kept).
- **2026-11-30** Result: other objects stopped popping, **trees still pop**.
  The tree culls have their own occlusion tests (`v_cmp_ge_f32` of the box
  depth against the min of four `image_load_mip` of the pyramid):
  `CS_Tree_BatchCull` (34816 B) at 0x13b4, 0x1534, 0x1dd8;
  `CS_Tree_BatchCull_ImposterOnly` (14208 B) at 0x13a4, 0x1524, 0x1dc0.
  `KEEP_AT`/`PASS_AT` now take several programs (`/`). Test:
  `VICTORY_PASS_AT=34816:13b4,1534,1dd8/14208:13a4,1524,1dc0` with the
  meshlet one off as before. Also reported: road textures low-res at
  speed (streaming falls behind).
- **2026-11-30** Result with the tree occlusion tests also forced to pass:
  trees are seen from afar, **vanish when the player gets near, then come
  back**. Not occlusion: the switch from the far version (impostor) to the
  near one (mesh, cross-faded), where for a while neither shows. Next: an
  F9 capture while a near tree is gone, to compare the impostor and the
  tree mesh draws (`MS_VS_OctaSLODWind`, the tree mesh shaders) at that
  moment.
- **2026-11-30** Captures (in `%LOCALAPPDATA%\victory\captures`): frames
  2926-2928 with a tree and a stop sign by the tattoo shop **missing** at
  about 10 m, frame 4124 (+ 4096.png) from closer with both **drawn**.
  Not only trees: props too. In 2928 the missing tree's **shadow is on the
  road**: the shadow pass draws the object, the colour (G-buffer) pass does
  not. Lead: the mid-distance version is drawn with an LOD fade (dither)
  that stays at fully faded out; the near version does not fade. Next:
  compare the G-buffer draws of 2928 and 4124 for the fade value (per
  instance, likely from title memory) and the draws that are empty.
- **2026-11-30** Dug into 2927 (far) and 4125 (near):
  - The missing tree is absent from the far frame's **depth** too, so it is
    not drawn faded: no draw puts it on screen. Its shadow is drawn.
  - Near only: `MSNC_VS_PropFoliageSkinDeferred` + `PS_PropFoliageDeferredTo_GBuffer`
    (the full tree) and `MS_VS_TransformD` + `PS_DeferredTextured` (the sign),
    GPU-driven draws (args at 0xd494xxxxx, written by culls).
  - Query results are not the cause: `resolve_queries` answers every
    occlusion query "visible".
  - **Caution:** in both captures every impostor draw (`VS_OctaWind`,
    `VS_OctaVsplitWind` and their shadow `Ortho` ones) ran with 0
    instances, whereas the earlier ghost capture had 53 of 90 drawing. The
    tree `PASS_AT` may invert the tree cull's test (`v13` may mean
    occluded), hiding the far trees: these captures are not clean for
    trees. The stop sign (not a tree) is clean evidence.
  - Next: the same spot with only `VICTORY_KEEP_AT=9856:87c`, F9 at about
    10 m (sign missing) and at 5 m (sign there).
- **2026-11-30** Owner's captures 2964, 3150, 5240 (launcher session, no
  indirect listing). In 3150 (trees gone, their shadows on the sand) the
  title **records** tree shadow draws (`VS_OctaVsplitWindOrtho` 520,
  `VS_OctaWindOrtho` 26) but almost no tree colour draws (`VS_OctaWind`
  0, `VS_OctaVsplitWind` 8, against 108 and 78 in 2964). So the CPU side
  decides not to draw them for the camera while it does for the shadow.
  Lead: a CPU visibility test that reads a small depth image the GPU makes;
  `texback.rs` copies GPU-written textures back to title memory only for
  the four water kinds, so the title would read stale bytes. Test:
  `VICTORY_TEXTURE_BACK` with the defaults plus every small R32/R16 kind
  of a frame (160x90f41, 80x45f42, 320x180f54, ...).
- **2026-11-30 correction:** impostor draws are `DrawInstanced` records
  `[vertices, instances, first vertex, first instance]`; counting work as
  the product of the first three said 0. They do draw: frame 3333 has 694
  `VS_OctaWind`/`VS_OctaVsplitWind` draws, 584 with instances (3,434).
  The "0 instances" lines above are wrong.
- **2026-11-30** `VICTORY_TEXTURE_BACK` with every small R32/R16 kind: **still
  vanish**. Owner's set 3333 / 3543 / 3844: a tall palm is **missing** (its
  shadow there), then a **ghost** (dithered), then **solid**. So the near
  version fades in from nothing: the far version (impostor) is drawn but
  shows nothing.
- The impostor pixel shaders kill a pixel when `alpha * fade` is under a
  4x4 dither threshold: `PS_OctaVsplit` (4032 B) `v_cmpx_gt_f32` at 0xc88,
  `PS_Octa` (3584 B) at 0xabc. Test: `VICTORY_KEEP_AT=4032:c88/3584:abc`
  (no kill): if the missing trees show up (as cards), alpha or fade is 0.
- **2026-11-30** Result with the impostor kill off (owner, walking up to a
  tree): seen at ~25 m, **gone at ~20 m**, seen at ~15 m, **gone at ~10 m**,
  seen at ~5 m. Two bands where it vanishes: the two LOD hand-overs
  (impostor -> mid mesh, mid -> near mesh). In a steady LOD band the
  object draws; while two LODs **cross-fade** both are invisible (the
  ghost of 3543 is the end of a fade-in). Same for props (the stop sign).
  So the fade value both sides of a cross-fade read is wrong (0, or
  stale). Not the impostor kill alone. Ideas, in order:
  1. Where the fade comes from: per-instance data (CPU-written, read
     through the heap by index; refreshed once a frame, `heap_buffers`)
     or a constant buffer; read the mesh shader of a fading prop
     (`MS_VS_TransformD` 559b5fad) for its source.
  2. Whether fading draws go through another pipeline state (stencil or
     coverage dither) that we set up differently.
- **2026-11-30** Tracing the fade, from the captures:
  - The 4x4 dither table (`0x18476352`, threshold `1 - 0.1 * n`) is in
    134 programs: the tree impostors (`PS_Octa*`, `PS_ImposterDeferredLod*`),
    shadow passes, `PS_CopyEntityMask`. **Not** in ordinary props: the
    stop sign's `PS_DeferredTextured` (bed1acf8) never kills a pixel (its
    live mask `s[84:85]` is only read), and its `MS_VS_TransformD`
    (559b5fad) has no dither either. So a prop's cross-fade is not done in
    its shaders: by the draw state (stencil reference or masks against a
    dither written beforehand), or by another pass (`PS_CopyEntityMask`).
  - Capture 3333: 1,431 draws test and write stencil (read 0xff, write
    0xff, pass 3, func 8 = always); stencil references 0x0, 0xff, 0x40,
    0x4, 0x8, 0x41, 0x42, 0x7, 0x2 are set. Next: the G-buffer draws
    of a prop while it fades (owner's F9 at the 20 m or 10 m band) and
    their stencil state and reference, against the same prop steady; and
    what `PS_CopyEntityMask` reads and writes.
  - Pipelines: device method 0x218 refuses some compute programs
    (`refused_by_0x218` up to 2,048 by code hash; none seen through 0x1f0
    by the same hash). Known (the title falls back to its XDAT form);
    not linked to this yet.
- **2026-11-30** Owner's ghost capture 11661 (a palm mid fade): G-buffer
  mesh draws do **not** test stencil (state `--`; only the impostors do,
  ref 0x3). Stencil is not the fade.
  `PS_PropFoliageDeferredTo_GBuffer` (64ea0f34, 3648 B) fades with
  interleaved gradient noise (0.06711056, 0.00583715, 52.9829189; plus a
  frame index from a constant at 0x5f0): kills at 0xcdc (`v_cmpx_gt_f32`)
  where noise > `alpha * fade`. The fade: constant buffer `s[8:11]` at
  **0x260** (in or out chosen by `s[4:7]` 0x20; 0x26c scales). So a prop's
  fade is a per-draw constant. Test: `VICTORY_KEEP_AT=4032:c88/3584:abc/3648:cdc`
  (impostor and foliage fade kills off; 3648 B is also `MS_VS_TransformD`'s
  length, which has no compare at 0xcdc). If trees stay through the fade
  bands, the constant at 0x260 reaches the GPU wrong: check how that
  buffer is bound and copied (root CBV, port constants).
- **2026-11-30** Result with the impostor and foliage fade kills off:
  **still vanish** (and leaves blocky, expected with the alpha test off).
  So the pixel fade is not what hides them: in the bands the object is
  not drawn at all (as frame 2927's depth already showed). What is left
  is upstream of the pixels: the LOD pick and the instance lists the
  culls write (`CS_Tree_BatchCull` 34816 B, `CS_Tree_BatchCull_ImposterOnly`
  14208 B for trees; the prop path for the stop sign), or the mesh
  shaders dropping primitives while a fade is under way.

## Where it stands (2026-11-30)

Objects vanish in the two LOD hand-over bands (~20 m, ~10 m) and show in
the steady bands. Ruled out: occlusion tests of the culls (terrain and
trees), GPU query results, texture copy-back of small depth images, the
pixel fade kills (impostor and foliage), stencil. Next: read the LOD and
fade selection of `CS_Tree_BatchCull` (what decides that an instance is
in a hand-over, and which lists it is appended to), with an F9 capture in
a band and the indirect records of that frame.

- **2026-12-02** Lead: the translator's loop caps (`lower.rs`: a pixel loop
  is cut at 128 iterations, a vertex or mesh one at 256, a compute one at
  4,096; a lane cut short drops its result). Test:
  `VICTORY_SHADER_LOOP_LIMIT=65536` for every stage (diag). A scripted
  capture at the house drew near terrain and tree batches the default run
  did not (one sample). The owner's drive (FSR Ultra Performance): **low
  frame rate with deep drops (median 20 fps, 10th percentile 2.6),
  objects still flicker, the water scramble still there**: unplayable.
  Not the fix: raising every cap costs a lot and fixes none of the three.
  (A capture of the first frame in the world shows white halos around
  trees and a dark sky: the first frame after loading, history not built.)

