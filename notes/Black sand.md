# Black sand (known issue, parked 2026-11-30)

> [!summary] Where it stands
> The near-camera ground by the water is never drawn by the terrain's
> colour pass: its indirect draws run **0 mesh groups**. The depth
> pre-pass still draws it, so it shows black (or the water shows through
> without the pre-pass). With **every** test of the meshlet cull switched
> off, 28 of 124 terrain draws still ran 0 groups: those tiles reach the
> cull with a meshlet count of 0 (the first dword of their per-tile bounds
> buffer, a heap slot picked by index) or never get a record at all. So it
> is a **data delivery** problem upstream of the culling, not a culling or
> shader-translation one. Start there: read, in a captured frame, the
> per-tile records (`CS_BatchCullBatchCSMeshlets` 4fb41636 reads 16-byte
> records from table `s0+16`; word0 & 0x1fffff = bounds buffer heap slot,
> word1 & 0x1fffff = instance slot, draw index = (word2 >> 24) << 10 |
> word1 >> 22) and the bounds buffer's first dword in title memory for the
> zero-count draws; check the host heap slot for that buffer.
> See also [[Distant trees and shadows]]: geometry missing beyond a
> distance may share the cause.

The ground near the camera by the water draws black, with smooth edges
that follow the terrain's contours and a dithered band where it meets ground
that draws correctly.

## What a capture shows (F9, `VICTORY_DUMP_TARGETS`)

- In the G-buffer, albedo (f27) and normals (f28) hold **nothing** there;
  depth (f19) does. The far ground is written.
- The terrain's G-buffer draws: mesh `df4b2c7798c14c90` + pixel
  `d9fcb8a4425fc59b` (most of it) and mesh `a6a6702e5c2a8ba9` + pixel
  `43fc2af1f70920f1`. Depth test: on, writes, "greater or equal" (reversed
  Z). Several depth-only mesh passes run before them (e.g.
  `cf9ea039f3cdb04d` x28, `3ce73e45a9c34935` x15).
- The TAA disocclusion masks mark the same region.

## Log

- **2026-11-29** Two lookup textures the terrain pixel shader picks by index
  (heap slots 16384 and 18688, 16xN half floats) were never made on the
  host: the background heap audit left them for later, and the "show after
  the upload" flip never made them. Fixed: the audit makes a slot whose host
  copy the title filled at once (`HostHeap::audit`). Both slots are made
  now. **The ground stays black**, so that was not (all of) it.
- **2026-11-29** The pixel shader has four discards (`v_cmpx` at 0xa4,
  0x380, 0x6c0, 0x6f8 of its 2368 bytes: an object fade, a distance fade on
  POS_W, and two tests of the albedo's alpha by mip level). With all four
  off (`VICTORY_KEEP_AT=2368:a4,380,6c0,6f8`; the switch does change the
  translation) the ground **stays black**: not the discards.
- **2026-11-29** Leaving out the depth-only passes
  (`VICTORY_SKIP_PIPELINES=` the five `MS_VS_Transform_PositionOnly` and the
  five ped variants): the near ground turns **transparent** instead of black
  (the water shows through). So the colour pass never covers it at all; the
  black came from the pre-pass's depth with no colour over it. The owner
  also noticed: only near the camera, never from afar.
- **2026-11-29** Why: the terrain mesh shaders (`MS_VS_TransformTerrainNormalTint`,
  `df4b2c7798c14c90`, `a6a6702e5c2a8ba9`) output a clip distance (clip_cntl
  0x400001: distance 0) that the pre-pass shaders do not. It is a hole
  marker: `clip0 = (v10 < -5000) ? -1 : 0`, where `v10` is the vertex's
  height, or -5001 for a hole. For vertices near the camera (`v37 > 0`) the
  hole test samples a 2048x2048 RGBA8 map around the camera (table `s1+64`,
  a texture object written through a UAV by the trail-map pass
  `PS_TrailMapPathSegmentGrassFlatten` 8a19c1635d1d81d2): a texel of exactly
  (1,1,1,0) marks a hole. Suspect: that map's contents on the host (never
  written where it should be, or written / initialised differently).
- **2026-11-29** The clip-distance export left out
  (`VICTORY_DROP_AT=22080:5558`; `DROP_AT` now drops exports too): still
  missing (weak test: an unwritten clip distance is undefined). Then the hole
  compare itself forced false (`VICTORY_KEEP_AT=22080:5390`; `KEEP_AT` now
  takes plain `v_cmp` too; the translation changes, checked offline): **still
  missing**. So the hole test is ruled out. The mesh shader's primitive
  export culls only bad indices.
- **2026-11-30** New lead: the same near-camera block (`v_cmpx_lt_f32 exec,
  0, v37` at 0xc14; `v37` = clamp(1 - distance/...), a nearness weight)
  also reads the trail map's blue channel x8 x `v37` as a "flatten" amount
  that displaces the vertex. Wrong map contents would push the near ground
  down under the water: black with the depth pre-pass (its depth, no
  colour), water showing through without it. Test:
  `VICTORY_KEEP_AT=22080:c14,5390` (block and hole test off).
  Result: **still missing**. The near-camera block is ruled out.
- **2026-11-30 (next)** The launcher turns on `VICTORY_INDIRECT_WINDOW=1`
  and `VICTORY_INDIRECT_BATCH=2` (indirect records clamped ahead, in windows
  and batches; `crate::indirect::bound_ahead` empties records that "ask for
  more than can run"). The log's indirect counters read 0 in that mode, so
  they say nothing. Test: both off.
  Result: **still missing**. Not the indirect windows or batches.
- **2026-11-30** Note: there are two terrain colour pairs; every switch so
  far touched only `df4b2c77`/`d9fcb8a4` (the PS switch also hit
  `43fc2af1`, same 2368-byte length). The other mesh shader,
  `a6a6702e5c2a8ba9` (14592 B), is untested. New diagnostic: in listed
  frames (F9), every one-record indirect call's record as it ran is written
  to `frame-N-indirect.txt` (`capture::note_record`), to see whether the
  near terrain draws get any mesh groups.
- **2026-11-30 FOUND where:** `frame-4539-indirect.txt`: 36 of 46 terrain
  colour draws (`df4b2c77`) and all `a6a6702e` draws ran **0 mesh groups**;
  the depth pre-pass draws all ran. Their records (0x3d50b620..0x3d50c1f0,
  16 bytes each) are written by `CS_PackInstances` c1488f48 and then
  `CS_BatchCullBatchCSMeshlets` 4fb41636 (op 188), which culls against the
  512x256 R32F depth pyramid (texture object 0x20108564e50) of the frame
  before. The pyramid is built by `CS_InitDepthPyramid4x4` 731d3da2, then
  `CS_InitDepthPyramidWithCpuOcclusion4x4` ec68a4e8 + `CS_DepthPyramid4`
  82849f7a + `CS_DepthPyramid1` 823508a8. The CPU-occlusion pass reads a
  128x72 R32F **placed texture the title's CPU rewrites every frame**
  (0xd5cac0000). Suspect: the host copy of it is stale (texture pass
  uploads title-filled textures when it sees writes, rechecks rarely), so
  the occlusion is from another camera position and culls visible ground.
  Test: `VICTORY_SKIP_PIPELINES=ec68a4e805ecba26`. Result: **still
  missing**; the capture (frame 5603) has no such pass and 60 of 125
  terrain draws still ran 0 groups. Not the CPU occlusion.
- **2026-11-30 (next)** Skip the cull pass itself
  (`VICTORY_SKIP_PIPELINES=4fb416369fc50b6e`): if the ground comes back,
  the culling decision is wrong (pyramid, tile bounds, or the cull
  shader's translation); if the draws then run 0 groups everywhere,
  `CS_PackInstances` leaves the counts to the cull pass.
  Result: **still missing**; capture frame 3569 has no cull pass and still
  31 of 121 terrain draws ran 0 groups. So the zeros come before the GPU
  culls: `CS_PackInstances` packs them from a 280-byte instance list the
  title's CPU writes. Suspect: the CPU culls those tiles itself, reading
  something the GPU wrote that never reaches title memory here (texture
  copy-back, `texback.rs`, covers only the kinds in `VICTORY_TEXTURE_BACK`).
- **2026-11-30** Test: the depth pyramid kinds copied back too
  (`VICTORY_TEXTURE_BACK=<defaults>,512x256f41,1024x512f41`): **still
  missing**.
- **2026-11-30** `CS_PackInstances` (c1488f48) does no culling: per listed
  tile, `groups = ceil(count / 2^shift)` of a count already in the record.
  No GPU pass writes those counts (only PackInstances' UAV covers them), so
  the **title's CPU writes 0** for the near tiles: CPU-side culling. The
  128x72 R32F occlusion image is written by no GPU pass either: the CPU
  rasterises its own occluders. Lead: one texture kind copied back to the
  CPU (`texback.rs`) fails every time ("could not be tiled e=Unsupported":
  an XOR swizzle mode, which `Layout::addressable` does not support), so
  the CPU never sees it. If it is the ocean height map, the CPU has wrong
  water heights (matches the old "water as a wall", "walking on the sea
  floor" bugs) and the water may occlude the beach. The warning now names
  the kind.
- **2026-11-30** Launch: the kind is **256x256, 4-byte texels (R32F, the
  ocean height map), swizzle 27 = `64KB_R_X`**. The GDK doc
  `features/graphics/scarlett-tex-layouts.md` says pipe-XOR modes (`_X`,
  `_T`) have patterns specific to the hardware (Anaconda vs Lockhart);
  `victory-formats` only has the non-XOR patterns from addrlib's
  `gfx10SwizzlePattern.h`. Real fix: add the `_X` patterns for Series X.
  Quick test first: a temporary switch (since removed) filled such a texture with the
  mean of what the GPU wrote (one value is right in any layout: a calm sea
  at the right height). Result: **still missing**, and the map's mean was
  1,000,000 (a "far" fill, not heights); it failed only on the first
  copy-back, later ones landed. Not the cause; the fill was removed (the
  warning that names the kind stays).
- **2026-11-30** Occlusion queries: answered "visible" always
  (`list.rs` `resolve_queries`), so not them. Rereading the cull-skip run:
  with `CS_BatchCullBatchCSMeshlets` skipped the near tiles stayed 0
  because that pass is what fills their counts; the GPU cull is still the
  one writing 0. Test: skip all four depth pyramid passes
  (731d3da2, ec68a4e8, 82849f7a, 823508a8). Result: **still missing**,
  44 of 50 terrain draws at 0 with the cull pass running. Not the pyramid.
- **2026-11-30** Read `CS_BatchCullBatchCSMeshlets` (4fb41636, 9856 B):
  one thread per meshlet; a visible one does `buffer_atomic_add 1` into its
  draw record, so 0 = every meshlet culled. Bounds (sphere centre, radius
  `v1`) come from a per-tile buffer whose descriptor is **picked by index
  from the heap** (`s_load_dwordx4 s[24:27], s[8:9], (s28 & 0x1fffff) << 5`).
  Radius `v1 <= 0` skips the frustum tests and leaves `v8 = 0` = culled. So
  a null host slot (zeros) culls the whole tile. Host buffer views are made
  only when a draw reads them through a table (`mirror`'s `later`); the
  audit skips buffers. Test: a temporary switch, since removed (audit makes
  buffer views as for a draw). Result: **still missing** (1M slots made, 40
  of 129 terrain draws at 0). Not empty bounds.
- **2026-11-30** The cull's occlusion block: box corners projected; if in
  front of the near plane (`v_cmpx_gt_f32 exec, 1.0, v1` at 0x87c) the
  pyramid is read with `image_gather4_l` (an explicit level; the translator
  already does four loads at that level, since D3D12's Gather has none),
  else visible. Test: `VICTORY_KEEP_AT=9856:87c` (occlusion test off, the
  frustum test stays). Result: **still missing** (29 of 39 at 0).
- **2026-11-30** Other gates in the cull: the meshlet count `s7` (first
  dword of the per-tile bounds buffer, a heap slot: `s[8:9]` is the
  ResourceHeap, user data 8) bounds the threads; and a normal-cone
  (backface) test for meshlets that carry a cone (`v_cmpx_ne_u32 exec, 0,
  v8` at 0x43c; `v10 = -1` = visible). Test: `VICTORY_KEEP_AT=9856:43c`
  (cone test off). Result: **still missing**.
- **2026-11-30 last try** Every test of the cull off at once:
  `VICTORY_PASS_AT=9856:4c4,568,5cc,630,68c` (new switch: those compares
  true in every lane; the frustum chain passes) and
  `VICTORY_KEEP_AT=9856:43c,87c` (cone and occlusion off). A tile still at
  0 groups then reads a meshlet count of 0 from its bounds buffer.
  Result: **still missing**; frame 4572: 28 of 124 terrain draws at 0
  groups. Parked as a known issue (see the summary at the top).
- **Earlier plan:** the owner's F9 capture of that last run is in
  `%LOCALAPPDATA%\victory\captures` (newest frame). Ideas, in order:
  1. Check whether the near terrain draws are there at all in the colour
     pass: compare the indirect arguments (mesh group counts at the
     `at 0x...` addresses) of the colour pass and the depth pre-pass. Near
     tiles may get zero groups from a culling compute pass of their own.
  2. Other near-camera paths in the mesh shader (`v37 > 0` block at 0xc14,
     the loop at label_4BD0) that could give NaN positions.
  3. Whether the near tiles use a draw or pipeline that is dropped (none
     were seen refused in the log).

## Ruled out earlier

The serialized pipelines of device method 0x1c8 (111 of 115 sampled exist
with the same shaders), the trail map, tiled weathering, the water's ray
pre-pass, the view sweep, the memory saver, code-table loads, ray tracing,
the 64x64 wind textures, the stale-view rule.

Related: [[GPU heap and textures]], [[Shader translation]],
[[Debug switches]].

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

- **2026-12-02 FOUND what runs empty:** the frame listing now carries a tile
  census after each dispatch of the terrain cull (`draw.rs`
  `cull_census`). The owner's captures at the shore (frames 5089-5091,
  5441-5443, 5860-5862): **the cull itself ran 0 groups** (its indirect
  arguments `[0, 1, 1]`, both dispatches of the frame), so no near tile
  got a mesh group. Its arguments (32 bytes at `0x235b6200`, in the
  title's 185 MB 32-bit region, which renderer port 1 runs in place) are
  set in one list by `CS_InitBatchCullDispatchArgs` (op 1350), then raised
  by `CS_Prop_BatchCull` (op 1353, 8 groups, through a UAV at table 1+8; it
  also writes the tile records at 0x2352b380), then read by the cull's
  `ExecuteIndirect` (op 1444). The cull's code (shaderdump): records of 16
  bytes at table 0+16 from record `s5 + group`; word 0 & 0x1fffff is the
  bounds buffer's heap slot, whose first dword & 0x1ffff is the meshlet
  count. (The census read the whole records buffer from 0, other passes'
  records included; it should start at the dispatch's base.)
  Suspect: in place (port 1) the UAV writes and the indirect read go
  through two placed buffers over the same memory, and the read does not
  see the writes. Test: `VICTORY_PORT_CONSTANTS=0`.
- **2026-12-02 (owner's drives, same shore):**
  1. `VICTORY_PORT_CONSTANTS=0` (port 1 off): **still black.** The cull now
     runs (about 9,830 groups a frame instead of 0), and the census reads
     the dispatch's own records (its base, user value 5, is 0): all 4,096
     tiles read have a meshlet count above 0, the same in title memory and
     the host copy. So the bounds data arrives. With port 1 on, the cull's
     arguments read `[0, 1, 1]` in the capture, but terrain draws still got
     groups: the capture read the in-place memory through another path; the
     share of near terrain draws at 0 is the same either way (24 of 54 on,
     63 of 168 and 34 of 99 off).
  2. Port 1 off **and every test of the cull forced to pass**
     (`VICTORY_PASS_AT=9856:4c4,568,5cc,630,68c`,
     `VICTORY_KEEP_AT=9856:43c,87c`): **still black**; frame 3808: 74 of
     114 `df4b2c77` draws and all 17 `a6a6702e` draws at 0, alike for the
     draws whose arguments the cull writes (0x27864b00, 15,600 dwords) and
     those elsewhere (0x2668xxxx). So those draws never get a tile into the
     cull's list: **the earlier "every cull test off" runs were made with
     port 1 on, where the cull never ran, and proved nothing.**
  The tile list (`table 0+16`) is written by `CS_Prop_BatchCull`,
  `CS_Prop_BatchNoCull`, `CS_Tree_BatchCull` and
  `CS_Tree_BatchCull_ImposterOnly` (UAV table 1+16). The near tiles are
  left out by `CS_Prop_BatchCull`, the same family as the tree culls
  (**[[Distant trees and shadows]]: near trees vanish**). Next: its tests
  (distance/LOD, occlusion, residency) one by one, as was done for the
  meshlet cull. No failed DirectStorage read in the drive's log.
- **2026-12-02 `CS_Prop_BatchCull` read** (17af15c4015cb4b6, 5,587
  instructions, shaderdump): it picks a detail level per instance from its
  distance (`v9`, 0 the nearest; a fade fraction in `v11`, tests at
  0x25ec/0x25f8), then branches per level (level 0 at 0x29b8, level 1 at
  0x274c, ...), each writing tile records with atomic adds. The level-0
  branch first reads two of the model's values (from the buffer
  `s[28:31]`): an index (`s27`, at `s91 + 12`) and a count (`s42`, at
  `s34 + 0x6c`); if the index is -1 or the count 0 it jumps past
  (label_395C) and **writes nothing**, with no fallback to another level.
  So a near instance whose level-0 data is not marked there is not drawn
  at all: the black sand's near tiles, and the near trees that vanish
  until their level 0 arrives ([[Distant trees and shadows]]). Lead: the
  near-detail data streams in late or never. Next: our DirectStorage's
  5 s summary (debug level: `VICTORY_LOG=info,victory_hle::modules::dstorage=debug`)
  while driving: requests, MB/s, busy workers, requests waiting.
- **2026-12-02 streaming keeps up** (owner's drive, 4 minutes, shore and
  trees, `VICTORY_LOG=...dstorage=debug`): 14-304 MB/s, at most 3 of the 16
  read workers busy, requests waiting mostly 0-40 (one spike of 204,
  cleared), never a wait for staging room. The near-detail data is not
  late on our side. Next: whether the level-0 values the batch cull reads
  are -1 in title memory or only in the host copy the card reads (a
  compare of the cull's whole input buffers in a capture).
- **2026-12-02 not a stale copy:** the batch cull's inputs (the 174 MB
  model buffer at 0x20b00000 through table 0+688, and the small tables at
  table 0+128 and table 1+0) lie in the 185 MB 32-bit region, which port 1
  runs in place: the card reads title memory itself there, so the level-0
  index of -1 is in title memory: **the title itself has not marked the
  near level loaded.**
- **2026-12-02 not the memory figures:** the title imports
  `GlobalMemoryStatusEx` (from `api-ms-win-core-sysinfo`, now bound to
  `xmem.rs`'s, which logs and, with `VICTORY_MEMORY_STATUS=console`,
  reports the title's 13.5 GB limit with half available) but never calls
  it in play (its crash reporter does); `XMemGetWorkingSetStatistics` is
  never asked either.
- **Where it stands:** the near level is never marked loaded by the title,
  while its streaming keeps up and nothing it reads is stale. Next idea:
  find the title's code that sets that index (a hardware write watchpoint
  on the model entry of a near tile, as `VICTORY_CLOCK_WRITER` did for the
  clock) and what it waits for (an I/O status, a GPU result read back, a
  budget of its own: its crash reports show its pools 94-95% full).
- **2026-12-02 level 0 is marked:** `VICTORY_WATCH_LOD0=1` capture at the
  shore (frames 5159-5161): every batch of the batch cull has its
  nearest-level entry set (78 and 86 batches, none at -1, none with 0
  parts). The level-0 skip is not what leaves the near tiles out. Next:
  the batch cull's own per-instance tests (code 28,800 bytes): keep every
  lane at its float tests (distance window 0x2a0, 0x2c0, 0x31c, 0x568;
  planes 0x9c0, 0xa80; depth-pyramid occlusion 0x15d8, 0x16d0, 0x1760,
  0x18c8; fade window 0x25ec, 0x25f8).
- **2026-12-02 the batch cull's tests are not it either** (owner's drive,
  `VICTORY_KEEP_AT=28800:2a0,2c0,31c,568,9c0,a80,15d8,16d0,1760,18c8,25ec,25f8`):
  still black; frame 3655: 54 of 117 `df4b2c77` draws at 0. **That test
  was wrong and proves nothing:** `KEEP_AT` makes a compare pick no lane
  (right for a pixel shader's discard, but for a cull's `v_cmpx exec` it
  drops every lane there), and several of those offsets are if/else
  branches computing fade values, not culling decisions. The batch cull's
  tests are still untested; they need reading site by site, then
  `VICTORY_PASS_AT` (true in every lane) on the real culling compares.
- **2026-12-02 not the depth test:** new diagnostic
  `VICTORY_DEPTH_ALWAYS=<hash prefixes>` (`pipeline/host.rs`: pipelines
  with those shaders pass every depth test). Scripted runs at the save's
  spawn on the beach (`VICTORY_KEYS` walks; captures, since the screen was
  locked), frames 3300 and 3600 with and without
  `VICTORY_DEPTH_ALWAYS=d9fcb8a4,43fc2af1` (both terrain colour pipelines,
  logged as changed): **the same black ground** under the plants. So the
  colour pass does not fail a test against the pre-pass's depth: it never
  draws there (no geometry for those pixels).
- The save's spawn is now on the beach with black ground in view: scripted
  runs can test the black sand from here on, without a drive (frame 3300 is
  in the world, standing).
- **2026-12-02 the batch cull's visibility is not it:** its lane tests are
  all structured if/else (none ends a lane; listed with their branch
  targets); the cull decision is a flag: at 0x2540 `v12 == -1` (visible)
  picks a level, else `v11 = -1.0` (nothing written).
  `VICTORY_PASS_AT=28800:2540` (every instance visible), beach spawn,
  frames 3300/3600: **the same black band** behind the grass.
- The near terrain variant `a6a6702e` / `43fc2af1` runs 0 groups in every
  listed draw (3 of 3 at frame 3300 of run N1; its counts at
  0x278c61d0, 0x278c61e0, 0x278c5c80). Its writer is not in the listing:
  **the frame listing is partial** (some frames list no terrain draw at
  all while terrain is on screen; noted 2026-11-29: about 1,200 of 6,000
  operations). Making the listing whole is what the next step needs: then
  the writer of those counts, and what it read, can be found.

- **2026-12-02 the frame listing is whole now** (`capture.rs`). It was
  partial because each line went under the frame being built when it was
  made. The title records lists a frame or two early, and with
  `VICTORY_THIN=1` our threads translate them a frame or two late, so most
  lists landed in frames nobody listed. Now a list's lines are kept until
  it is submitted (`capture::submitted`, and `submitted_in` where the
  submission line unfolds translated recordings) and written then, under
  the frame the title submitted it in, behind a `LIST recorded from frame
  N, submitted in frame M` line. Queue lines (`SUBMIT`, `RUN`, `WAIT`) use
  `op_now`. Indirect records take the nearest listed frame and say
  `(recorded in frame N)` when it differs; their read-back buffers stay
  alive once written out (freeing them under lists translated late
  removed the device). Frame 3300 of the beach run: 17 MB of lines, against
  2.9 MB before.
- **2026-12-02 who writes the near terrain counts** (run L2, beach spawn,
  frame 3300): the near variant `a6a6702e` ran **0 of 48** draws (38 at
  `[0,1,1]`), the far one `df4b2c77` 228 of 502. Their indirect arguments
  (e.g. 0x2669e130) lie in one buffer (0x2669c000, 14,560 words) that only
  two passes write: `CS_PackInstances` (`c1488f48`, clears/sets up) and
  `CS_BatchCullBatchCSMeshlets` (`4fb41636`, 707 groups). The meshlet cull
  adds 1 to `args[draw]` for each record it keeps, where the draw index
  comes from the record itself (`(w1 >> 22) | (w2 >> 24) << 10`); a draw
  whose lookup entry (s0+0, 0x23573e00) is -1 is counted with no test at
  all. So a draw that never counts is a draw **no record names**: the
  records (s0+16, 0x234ebe00, 2 MB) are written by `CS_Prop_BatchCull`,
  `CS_Prop_BatchNoCull`, `CS_Tree_BatchCull` and
  `CS_Tree_BatchCull_ImposterOnly`, which pick the level of detail per
  batch. Next: how `CS_Prop_BatchCull` picks the level (distance against
  thresholds in its constants: camera position, screen scale): if it never
  picks the nearest level, that is the black ground, and maybe also the
  near trees that come and go.
- **2026-12-02 the level choice is not it** (`VICTORY_PASS_AT=28800:2488`,
  checked live: the translation differs with it): every instance of
  `CS_Prop_BatchCull` takes level 0 where its batch has one (the distance
  test against the batch's first threshold, constants at +0x48: four
  distances, the camera at s36..s38). Beach spawn, frame 3300: **the same
  black band**, the near shader again at 0 of 12. How the cull picks: level
  count from which thresholds are >= 0; level 0 if the distance is under the
  first; a fade fraction can push a level one further (flag bit at s34+s44,
  fraction < 0.5 or < 1/255).
- **The meshlet cull does not drop it either** (`VICTORY_PASS_AT=9856:2598`,
  its last gate forced open, every record counted): far shader 214 of 487
  draws run (as before: most empty draws have no records at all), near
  shader 0 of 13. So **no record names the near shader's draws.**
- What `a6a6702e` is: not a near level. Each ground tile's draws come as two
  or three `df4b2c77` draws then one `a6a6702e` (draw indices d, d+1, d+2,
  d+3); near tiles run their `df4b2c77` draws with many groups (140, 162).
  So it is a fourth part of a tile with its own shader (a layer or
  material), the one part never sent. In the batch cull a model's parts
  are 12-byte entries (at s10 + 12 * index, word 1 low 24 bits = meshlet
  count); a part whose word 0 or meshlet count is 0 is skipped. Next: read
  the near tiles' part entries for that fourth part in title memory (the
  model buffer, table 0 dword 688), and see whether they are 0 (data the
  console fills and we do not) or whether a mask skips them.
- A census of the meshlet cull's records read on the CPU at recording time
  does not match the counts (another moment or another dispatch): records
  must be read on the card's side, as the indirect records are.
- Files of the frame listing that show 0 bytes in a folder listing are not
  empty: the game was closed with them open (`wc -c` gives their size).
- **2026-12-02 the ground does not come from the batch culls at all.**
  - The batch cull's model data (decoded from its code; all offsets in the
    model buffer, the whole 185 MB region from 0x20b00000): batch +8 its
    model, +12 its level-0 entry, +0x4c its part table, +0x50 the part
    limit; model +0x48 four level distances, +0x68 its first part, +0x6c..
    where levels end (level 0 is the first part alone), +0x88 the draw of
    part 0; a part is 12 bytes (word 0 a heap slot, 0: skipped; word 1 low
    24 bits its meshlets). The `~parts` lines of the listing print it for
    every model the prop culls (`17af15c4`, `fdd56d97`) read.
  - **Read it only with `VICTORY_THIN` off.** With it on, our translation
    runs late and the CPU read sees later frames' data in that per-frame
    memory (models then seemed to lie inside the meshlet cull's draw-count
    buffer, every part's word 0 was 0). With it off the data is sane.
    `VICTORY_THIN` off does not change the black ground (run T0).
  - With it off, the prop culls' models name 1 of 105 far ground draws and
    none of the near ones. Making them emit nothing
    (`VICTORY_KEEP_AT=28800:78`, their first thread check) leaves the
    ground counts as they were (234 of 517); the same for the tree cull
    (`VICTORY_KEEP_AT=34816:78`: the big tree on the left is gone, the
    ground and its black band unchanged).
  - What writes the ground's counts: `CS_PackInstances` (`c1488f48`, code
    384 bytes) takes a list of draws (s0+0: index | shift << 29) and turns
    the instance count in each draw's indirect arguments (s0+16) into
    groups, `(count + 2^shift - 1) >> shift`. No pass of the frame writes
    the ground draws' slots before it (no view, root view, copy or written
    value covers them), so the instance counts are most likely written by
    the title's CPU into that per-frame memory. Next: read, on the CPU, the
    count in each listed draw's slot when `CS_PackInstances` is recorded
    (with `VICTORY_THIN` off): is the near part's count 0 there (the title
    wrote nothing for it: then why), or is it set and lost on our side?
- **2026-12-02 the CPU does not write the ground's counts either** (run Q0,
  `VICTORY_THIN` off; new `~pack` lines after each `CS_PackInstances`: the
  draws in its list and the instance count each holds in title memory when
  it is recorded). Two packs a frame (199 and 632 draws). Only 19 of 112 far
  ground draws are in a pack list, with count 0 in title memory, and they
  run all the same (draw 400: 0 there, 1 group on the card); 2 of 10 near
  ones are listed, also 0. So the far ground's groups come from the meshlet
  cull's records after all, from a producer that is neither batch cull
  (both knocked out above without a change) nor the CPU's counts. The
  earlier finding "no pass writes the ground's slots" was too quick: the
  meshlet cull does, from records.
- Next: read the meshlet cull's input records **on the card** (copied to a
  read-back buffer just before its dispatch, as the indirect records are),
  tally them by draw: whether the near part's draws are named at all, and
  which records name the far ground's (their heap slot and instance words
  say which pass wrote them). The records buffer is 2 MB, written by every
  batch cull of the frame and perhaps by records the title leaves from an
  earlier pass or frame.
- **2026-12-02 the meshlet records name no ground draw** (runs R0, R1:
  `copy_cull_records` copies the meshlet cull's input records to a
  read-back buffer just before its dispatch, `frame-N-buffers.txt` tallies
  them by draw). They name 30 prop and tree draws and none of the 60
  running far ground draws.
- **The CPU writes `[0, 1, 1, 0]`** in every ground draw's arguments
  (run S0: each indirect record now carries the words in title memory when
  the call is recorded, `cpu Some([..])`). The counts come from the card.
- **The writer is `9209777e`**, an unnamed batch cull (11356 bytes of
  code, 33 groups, between `CS_Prop_BatchCull` and the no-cull prop pass).
  The batch culls all write through a view over the whole 185 MB region
  (`Uav s0+1480: uav resource .. buffer Some((0x20b00000, 182452224))`),
  which the address scans missed: they matched only placed views.
  Skipping it (`VICTORY_SKIP_PIPELINES=9209777e8face9dd`, run S1) leaves
  every `df4b2c77` draw at 0 groups (158 of 386 ran before).
- **But those draws are ground cover, not the sand.** With `9209777e`
  skipped the grass and shrubs on the beach are gone and the black sand
  looks the same as before. So `df4b2c77` (and its near part `a6a6702e`)
  are the plants on the ground; the findings above about "ground draws"
  are about them. The sand itself is some other draw, not found yet.
- **2026-12-02 hunting the sand's own draw** (beach spawn, frame 3300,
  `VICTORY_SKIP_PIPELINES`; screenshots need the screen unlocked, else use
  `VICTORY_CAPTURE` pictures; the time of day differs between runs, so
  compare the sand, not the overall light). Skipped, and the grey sand by
  the water plus the black area under the grass stay as they were:
  - `df4b2c77` + `a6a6702e` (the grass: only the grass goes);
  - the other G-buffer mesh pipelines with the same three targets
    (`c89489af`, `adc5c689`, `89a62261`, `63083c77`, `ab86c58d`,
    `4d13d75c`: the big tree and the mossy rocks go);
  - the compute passes that write albedo/normals through UAVs
    (`565cc0b3`, full screen from depth; the `54bcc847` family of 8
    indirect passes; `e4a9f58e`, `c4183d3c`);
  - the 10 active deferred-material draws at the end of the frame (a
    triangle instanced over screen tiles, `[3, tiles, 0, 0]` at
    `0xd9991f100..`; they test the main depth and write albedo/normals
    through UAVs): `167501e8`, `11ecd5ec`, `82461328`, `78e920c1`,
    `2b9a4af6`, `643bfd75`, `a2907e24`, `228f9647`, `cadace78`,
    `12266b88`.
  Not drawn by a `ff2afa5e`-style pass either (no targets, a pixel shader:
  that is the shadow map, 1024x4096).
- Next (stopped mid-way): bisect the **depth-only** pipelines drawing into
  the main depth (`0x3d91fe30`), to find the draw that lays the black
  area's depth (skipped, the area turns see-through); then its colour
  twin. Groups ready: `3ce73e45` (54 draws); `cf9ea039` + `8563c39d`;
  the rest (`ce7547ba`, `22815084`, `30332cf8`, `5e0541f5`, `b354dadf`,
  `e63c35e6`, `09dcdb58`, `3d737a1c`, `ef5353ad`, `14b229d6`, `742ee914`,
  vertex `afad6291`). Also open: whether the grey band by the water is
  sand at all or the water's shore shading.
