# Debug switches

Diagnostics build: `cargo build --profile diag -p victory --features diagnostics`
(`target\diag\victory.exe`; the launcher prefers it over the release build).
The launcher passes only its own settings, so a test with other switches is
started from a script that sets them (copy the launcher's settings).

## Frames

| Switch | Effect |
|--------|--------|
| F9 in game | saves the next three frames to `%LOCALAPPDATA%\victory\captures` |
| `VICTORY_CAPTURE=<dir>` | saves presented frames (powers of two, or `VICTORY_CAPTURE_FRAMES=a,b`); the folder must exist. A listed frame's `ops` file has each list it submitted, whenever recorded or translated (since 2026-12-02; before, most lists were missing) |
| `VICTORY_DUMP_TARGETS=1` | also every render target of those frames |
| `VICTORY_LIST_SLOTS` | slot lines (`~slot`) in `frame-N-ops.txt` for those pixel shaders (the terrain's are always listed) |

## Where the time goes

| Switch | Effect |
|--------|--------|
| `VICTORY_TIMELINE=<file>` (`_AT` s, `_FRAMES`) | Chrome trace + `.txt` summary of the chain each frame's present came out of |
| `VICTORY_PROFILE=<from s>,<to s>,<ms>,<file>` | samples the busiest threads' stacks (`module+rva`) |
| `VICTORY_PROFILE_LEAF=1` | only where each thread is + the top stack word: no unwinding (unwinding the title's threads can fault and take the process down) |
| `VICTORY_PROFILE_OURS=1` | only our threads (`victory-*`), which unwind safely |

Our addresses: resolve with dbghelp against `target\diag\victory.exe`
(`SymLoadModuleEx` at a base, `SymFromAddr`). `ntdll` ones: its export
table (`ZwDelayExecution` = Sleep, `ZwWaitForAlertByThreadId` = Rust
lock/park waits, `ZwGetWriteWatch` = write tracking).

## Narrowing down

| Switch | Effect |
|--------|--------|
| `VICTORY_SKIP_PIPELINES=<hash>,..` | draws and dispatches of pipelines with those shaders are left out |
| `VICTORY_DROP_AT=<code bytes>:<hex offset>,..` | stores at those offsets of that program are left out |
| `VICTORY_KEEP_AT=<code bytes>:<hex offset>,..` | the `v_cmpx` at those offsets picks no lane (a pixel discard there discards nothing) |
| `VICTORY_HEAP_AUDIT=<slots>` | heap slots checked a frame (0: off) |

`<code bytes>` is the size `shader-info` prints ("native Ps 2368 B").
Translator switches are part of the shader cache key (`shader_cache.rs`):
add a new one there.

Related: [[Shader translation]], [[GPU heap and textures]].

## Performance findings (2026-11-30, Series X, 4K output)

- ~53 ms a frame (~19 fps). The title's main thread mostly waits in a
  `MONITORX`/`MWAITX` loop on a fence value in memory: for its GPU work
  to be reported done.
- Our submitting thread (`victory-submit`) waited ~25 ms a frame "for
  flights" (`host.rs` `relay_wait`, WHY_READ): small fills of the title's
  constants inside the 174 MB heap, which is declared shader-written as a
  whole. `VICTORY_FILL_TITLE=2` cuts that wait to ~8 ms but the frame does
  not get faster: in that scene the GPU is 87-97% busy.
- `VICTORY_BARRIER_TEST=groups` (timing only, unsafe): ~53 -> ~50 ms; the
  ~888 full barriers a frame are not the main cost.
- `VICTORY_GPU_TIMING=1`: the title's lists ~64 ms of ~75 ms a frame (in
  that slower mode), our upload preludes ~7 ms, copy-back compares
  ~3.6 ms. Per-command times need `VICTORY_D3D12_DRED` with markers (not
  `light`).
- The profiler: `VICTORY_PROFILE_LEAF=1` / `VICTORY_PROFILE_OURS=1` (above).
- Per command (`VICTORY_GPU_TIMING=1 VICTORY_D3D12_DRED=1`, 280 s): 56.3 ms
  a frame over ~10,000 commands, very flat (the largest, foliage, 2.5 ms):
  indirect 29.1 ms in 7,563, dispatch 18.2 ms in 1,678, our `alias`
  copies 3.9 ms in 85 (~46 us each), draws 2.4, mesh 2.2. No single slow
  shader: per-command cost dominates. The alias copies are all R32_UINT
  written, R9G9B9E5_SHAREDEXP read (`texture.rs`, through a buffer):
  a direct texture copy (allowed for that pair) or format casting could
  halve or remove them.
- 2026-11-30: alias copies of that pair are now one direct texture copy
  (`texture::copies_directly`, `VICTORY_ALIAS_DIRECT=0` for the old way):
  3.9 -> 1.45 ms a frame for the same 85 copies, the longest 0.53 ->
  0.09 ms (run gputime3); GPU test `alias_copy_tests` checks it bit for bit.
- Upload side (run gputime3/profile-ours): the submitting thread's
  "refreshes" (~12 ms a frame, 10,199 of them, 89% known to copy nothing)
  are real copying plus hand-offs: the four `victory-wide-*` helpers are
  idle 77% and otherwise in `memcpy`. Making the "nothing new" check
  cheaper would not help; copying less would. `VICTORY_INPLACE=1` opens
  windows of private memory in place (no copy); `=2` buffers too (not
  with late waits). Page-pool memory (type 0x40000 in the "copied from"
  lines: most big copied ranges) cannot be opened: its section is made
  `SEC_RESERVE`, which `OpenExistingHeapFromFileMapping` refuses
  (`inplace.rs`). Opening it would need the pool made `SEC_COMMIT`.
- `VICTORY_INPLACE=1` A/B (runs inA/inB, GPU-bound spawn, ~97% busy):
  copies 49-60 -> 38-48 MB a frame, frame ~46-51 -> ~44-47 ms. The owner's
  look: no new glitch (the shadows' known issue unchanged). Now in the
  launcher's fixed settings.

## Memory: can the copies go? (census, 2026-11-30)

`VICTORY_INPLACE_PROBE=1` (run census, 150 s): host copies 4.7 GB, 3.85 GB
of them windows outside buffers. The windows lie over: page-pool views
with holes 2.53 GB, private not committed whole or guarded 0.62 GB,
private committed whole 0.39 GB (in place since `VICTORY_INPLACE=1`),
page pool in one run 0.07 GB, scattered 0.04 GB. The title's views of
physical pages: 135,840 mappings, all but 6 a single 64 KiB page. The
probe: a committed section opens as a heap and keeps working whatever the
views do; a reserved one is refused. But a buffer needs one contiguous run
of the section and the windows are made of scattered pages; tile mappings
into such a heap remove the device. So the page pool cannot be read in
place without every shader read going through a page table, and making
the 6.2 GB pool `SEC_COMMIT` would charge it all at once (7.6 GB left to
commit at that moment). Not pursued. The PC: 32 GB, ~1.4-1.8 GB free in
game.

## Stutter and RAM (2026-11-30, the owner driving 6 min)

`VICTORY_LONG_FRAMES=100` (frames over 100 ms logged, `meter.rs`) beside
`typeperf "\Memory\Pages Input/sec"` (1 s): 548 long frames. In seconds
with one the system read a median ~15,000 pages/s back from disk, against
~6,500 in seconds without; 88 of 208 such seconds above the 90th
percentile of the calm ones. Free RAM: median 748 MB, least 38 MB. The
process: 35.3 GB private, 18.5 GB of it in memory, 2.1 GB left to commit.
So paging is a major cause of the stutter.

What holds it (end of that run): windows 5.3 GB over 4.2 GB of title
memory (1.1 GB copied twice or more), of which 3.3 GB of pages were ever
copied (~2 GB never filled); our own allocations 3.2 GB in 3.0 million
blocks (2.98 million under 4 KiB); texture staging 0.7 GB; shared with the
card 12.0 GB. Leads, by RAM per effort: find the 3 million small blocks
(`VICTORY_HEAP_SITES`); one copy for overlapping windows; windows backed
only where copied.

## Who holds the small blocks (heap sites, 2026-11-30)

`VICTORY_HEAP_SITES=<file>` (`heapsites.rs`: one small block in 256
followed from the allocator, its call stack kept; written at each memory
line). The owner's drive: 3.45 million small blocks. The top holders:
`book::note` (~365,000 blocks) and `book::made` via `host::name`, the
texture book; `HostList::ran_indirect`, every indirect execution noted;
then pipeline creation (`create_stream`, `GraphicsState::read` CStrings)
and `descriptor::words_for` (BTreeMap of view shapes, ~230 MB). The book
and the indirect notes are diagnostics, on whenever any device-removed
tracing is (`book::on`: `dred_any()`), and the launcher sets
`VICTORY_D3D12_DRED=light`: every session pays for them.

A/B (runs dredA/dredB, 230 s): with `DRED=light` our own allocations 2,384 MB
in 2.37 M blocks, frames 54-67 ms; without 1,872 MB in 1.55 M blocks,
45-56 ms. Crash tracing is now an off-by-default launcher setting.

## Where performance stands (2026-11-30, evening)

Same automated spawn, today's launcher defaults (`VICTORY_INPLACE=1`, no
device-removed tracing, direct alias copies): a steady 41-46 ms a frame
(~22 fps), GPU ~78% busy, against ~53 ms (~19 fps) in the morning.
`VICTORY_FILL_TITLE=2` again: waiting for flights 25 -> 6 ms, but frames
erratic (42-78 ms, a 413 ms spike): the work piles up at landings. Off.
- Our GPU lists (preludes, ~73 a frame): a prelude holds the transitions
  that bring each texture to the state its list starts in, twin copies and
  texture uploads (`host.rs` `prelude`); it must run right before its own
  list (its transitions follow how the list before left each texture), so
  preludes cannot be merged or moved ahead. The "37 us a list" floor was
  the timing mode's (each list run and waited alone); in play they share a
  batch with the title's lists. Not pursued.

## Merging indirect calls: not possible as the title binds (2026-11-30)

The owner's captures (frames 10874, 5469: 10,667 and 19,884 one-record
indirect calls): no two neighbouring calls in a list are identical once the
record address is set aside. 55-63% of neighbours share pipeline and
targets but differ in `u9`/`u10` (descriptor tables: a block of the heap
per draw), `u13` (root constant), `root2`/`root3` (root views), `u14`.
ExecuteIndirect can change constants and root views per command but not
descriptor tables, so these cannot become one call without making every
translated shader bindless (heap indices as per-draw constants, new root
signatures, a pass writing merged arguments): a redesign with an uncertain
gain on the card (each draw keeps its own state). Not pursued.
Scripts: scratchpad `runs.py` / `diffs.py` (parse `frame-N-ops.txt`).
- FSR 4 Performance A/B (runs fsrA/fsrB, 230 s, today's defaults): the
  game's own upscaler (2560x1440 input) 51-73 ms a frame; FSR 4.1.2
  Performance (1920x1080 input) 44-63 ms, the last five 44-49 ms. GPU
  ~75-80% busy in both. Roughly 15-25% faster once settled, but the
  baseline ran slower than an hour earlier in the same spawn (41-46 ms):
  the owner was driving in both runs (realistic, but not the same route),
  so the two runs are not like for like. The owner's feel decides.
- Release against diagnostics build (runs relA/relB, same cutscene at the
  marina): steady frames 42-51 ms (diag) against 33-49 ms (release), about
  10% faster; the diag run's spikes (410, 1,203 ms) partly from building
  pipelines first in that scene. The launcher now runs the release build,
  the diagnostics one only with "Crash diagnostics" on (F9 captures need
  it). Keep `target\release` built: `cargo build --release -p victory`.
- Prelude pool (`VICTORY_PRELUDE_POOL`, on; idea from the foxhound fork's
  3d52ac8a9, written anew here): a list takes a prelude when a submission
  first needs one and gives it back at its reset. Runs poolA/poolB (230 s,
  standing): preludes made 1,980 -> 472 (190,373 reuses); private 31.5 ->
  30.2 GB; held in RAM 22.9 -> 19.8 GB; the PC's free RAM 866 -> 4,172 MB.
  Frames 39-44 ms (off) against 43-53 ms (on) in that pair: within the
  run-to-run spread seen in this spawn, to watch in play.
- Window grid A/B (runs winA/winB, 230 s standing, `VICTORY_INPLACE=1`):
  4 MiB grid: windows 3,952 MB over 3,596 MB of title memory, 2,271 MB of
  their pages ever copied, private 29.7 GB, 1.1 GB free. `VICTORY_WINDOW_KB=1024`
  with `VICTORY_WINDOW_TAILS=1`: windows 3,838 MB but over only 2,207 MB
  (1.6 GB now in more than one window: the finer windows of slots stay
  beside the longer ones lists take), private 29.5 GB, 1.2 GB free. No
  gain: kept off. What would pay: one copy per byte (an ask takes or
  grows the window that holds its range instead of a new one beside it)
  and windows backed only where copied (~1.7 GB never filled at 4 MiB).
- Windows backed only where copied: the card side works (probe
  `a_reserved_buffer_takes_tiles_the_cpu_writes`, `tiles.rs`: a reserved
  buffer takes 64 KiB tiles of a heap in the PC's memory that the CPU maps;
  the owner's card, debug layer on, no message). The CPU side is the cost:
  a window's bytes would no longer be one run of the CPU's memory (each
  tile lies where the heap has room), and some 25 places in `shadow.rs`
  and `land.rs` read and write a window through one pointer (refresh,
  snapshots, compares, write-back, the wide threads). Opening lazily
  committed memory instead is closed: tile mappings into an opened heap
  remove the device (`inplace.rs`). So it is a rework of the window code
  by pages, not a switch.
- `VICTORY_WINDOW_TAILS` alone, 4 MiB grid (run winC against winA): windows
  3,952 -> 3,849 MB (over 3,395 MB), private 29.7 -> 29.3 GB, held in RAM
  22.6 -> 21.8 GB, free RAM 1.15 -> 1.21 GB, frames the same. Now on by
  default (`=0`: windows of root views from the 4 MiB line, as before).
- Frame generation (`VICTORY_FRAMEGEN=1`, `framegen.rs`, with FSR on):
  AMD's analytical generator (FSR 3.1.6; `VICTORY_FRAMEGEN_ML=1` the ML
  one, which wants a camera pose we do not give). Diagnostics:
  `VICTORY_FRAMEGEN_ONLY_MADE=1` shows only the made frames,
  `VICTORY_FRAMEGEN_DEBUG=1` AMD's debug view in them. The owner's debug
  view while driving (2026-11-30): the title's motion vectors and AMD's
  own optical flow agree (forward motion split left and right, the car
  apart), depth plausible: the inputs are right. Ghosts behind the car
  at ~14-17 native fps are the generator's limits at that rate. The HUD
  is still made between frames (no HUD-less picture given).
- Frame generation, later the same day: with the inputs right, the owner
  found AMD's ML generator (4.0.2) the better one, ghost of the car gone:
  it is now the default (`VICTORY_FRAMEGEN_ML=0`: FSR 3.1.6). The HUD is
  kept as drawn (a picture without it, copied right before the title's
  interface draw, paired by the texture presented). In the launcher as
  "Frame generation".
- Frame generation and the drops (2026-11-30). Standing A/B (runs
  fgOff/fgOn, FSR Performance): the same frames per 5 s (105-155 in the
  world) and the same dips (74-86) with and without it; our lists were
  never waited for; the card at 11.5 of 14.2 GB. Not the cause. The
  owner's drive with it on (`VICTORY_LONG_FRAMES=100` and `typeperf`):
  227 frames over 100 ms, 49 over 166 ms (under 6 fps). Seconds with one
  read a median 8,200 pages a second back from disk, against 2,800 in the
  others: paging is part of it; the worst (550-630 ms) came with little
  paging, cause unknown. Per frame in the world (median of 89 seconds):
  51 ms, 34.5 of it preparing on the submitting thread, of that copying
  shaders' writes back to title memory 18.4 ms (10.5 MB) and copies up
  10.8 ms. The copy-back is the largest single cost of a frame: what the
  shaders write, marked by pages, would copy back only that.
- Copies compared on the card from 1 MiB on 16 GB cards (runs cardA/cardB,
  standing in the world, FSR Performance): the buffers shaders write most
  are 2-2.5 MiB, under the old 4 MiB line, and were compared on the CPU
  several times a frame. With `VICTORY_CARD_BUFFERS_MIN_MB=1`: 43.5 ->
  37.5 ms a frame (frames per 5 s 110-124 -> 134-140), copying back
  19.4 -> 13.6 ms, preparing 33.8 -> 25.4 ms, the card's memory the same.
  Now the default for budgets between 12 and 20 GiB.
- `VICTORY_COPY_WHOLE=1` (diagnostics, `shadow.rs`): every refreshed range
  copied whole, whatever the write watch says. With
  `VICTORY_LIGHT_REFRESH=0`: ~1 fps (7 GB copied a frame), for short
  checks only. See [[Rewrite]].
- `VICTORY_CARD_BUFFERS_MIN_KB=256` A/B (runs kbA/kbB, standing, FSR
  Performance, on top of the 1 MiB default): 37.7 -> 36.8 ms a frame,
  copying back 12.6 -> 11.7 ms: within the runs' spread, not made the
  default. What is left of the copy-back is not the compares: the card
  really writes ~12 MB a frame that goes back to title memory, ~1 ms a MB.
  Open question for item 3: how much of it the title's CPU code ever reads
  (much of what shaders write is read only by the card again); copying
  back on demand (a page goes back when the CPU first touches it) would
  skip the rest.
- `VICTORY_BACK_READS=1` (`crates/victory-gpu/src/backreads.rs`): every
  4 KiB page a copy-back writes gets the guard flag; the first touch after
  that says who used the bytes. Run backreads3 (standing, 4K, the game's own
  upscaler; the probe slows frames to ~90 ms, the counts are what
  matter), per frame in the world: ~10.7 MB copied back; the title's code
  touched first ~0.04 MB (its image 0.02 MB written, the C runtime's copies
  0.02 MB read); our own copies wrote ~2.2 MB first (copied back again
  before anyone read it); the rest, ~8.5 MB, nobody touched. Our copies
  also look at ~30 MB of those pages a frame (snapshots and compares for
  other copies of the same memory): the pages are guarded again after
  that. Over the run 23.6 GB went back, 66 MB of it was used by the title,
  4.8 GB lost its guard to protection changes (nearly all while loading).
  So ~99.6% of what the copy-back writes the CPU never reads. Copying back
  on demand (keep the card's bytes aside, put a page back when the title or
  one of our copies first touches it) would skip nearly all of the ~12 ms;
  our own readers (other copies' snapshots of the same pages) are the part
  that has to be handled, not the title. The first run crashed: a guard
  fault on a page whose bytes were already counted went unclaimed; every
  page ever guarded is now claimed.
- `VICTORY_LAND_DROP=1` (`land.rs`, wrong on purpose): what the card wrote
  is fetched and taken into the CPU side's copy but never put into title
  memory: the most landing on demand could save. Runs dropA/dropB
  (standing, 4K, the game's own upscaler, the last 30 world seconds): copying back
  16.1 -> 12.1 ms, preparing 28.6 -> 22.0 ms, copies 59 -> 25 MB (title
  memory no longer changes under other copies), and yet 22.4 -> 23.3 fps
  (~4%): the card is ~98% busy by its clock in both. So landing on demand
  was not built: with the card the limit, the CPU's copy-back is mostly off
  the frame's path. The next gains are on the card's side.
- Card profile 2026-12-01 (run gputime4, `VICTORY_GPU_TIMING=1
  VICTORY_D3D12_DRED=1`, standing, 4K, the game's own upscaler; timing runs each
  list alone, so totals are serialized): the title's commands 43-48 ms a
  frame over ~1,560 pipelines and ~9,700 commands (indirect 20 ms in
  ~7,500, dispatch 17 ms in ~1,690, mesh 2, draws 2, alias copies 1.5).
  The 40 heaviest are only ~20 ms; the largest are the lighting passes,
  each 0.5-1.9 ms: VS_TiledLighting 1.85, CS_Gather_Classified_2 1.39,
  CS_ScreenProbes_ActivateRays 1.29, CS_ScreenProbes_TemporalResolve_
  ReflectiveCaustics 1.28, CS_FinalGather_0_1_1_0 1.22, CS_TAA2_Resolve
  1.16, CS_GenerateShadowMasks_Checkerboard_NoHair 1.01. No single slow
  shader, as on 2026-11-30. By list: the title's lists 63-67 ms (46-48
  noted, ~18 ms our work recorded among them, barriers, sending), our
  preludes (refreshes of copies) ~10 ms in 83 lists, compares of copies
  in the card's memory ~5 ms in 35. So about 15 ms of the card's time is
  the layer's own work on the same queue as the title's. Ranking script:
  session scratchpad gpurank.py (averages the last 12 lines, names from
  all-shaders.txt).
- Card compares A/B 2026-12-01 (standing, 4K, the game's own upscaler, the last
  30 world seconds): default 1 MiB cutoff (cmpA) 22.5 fps, 44.4 ms, card
  98% busy, copying back 16.8 ms; `VICTORY_CARD_BUFFERS_MIN_MB=16` (cmpB)
  12.3 fps, 81.5 ms, card 64% busy, preparing 75 ms, copying back 39 ms;
  `VICTORY_CARD_BUFFERS=0` (cmpC) ran the PC out of memory while loading
  ("memory allocation of 11059200 bytes failed"), no world numbers. The
  ~5 ms of compares on the card are far cheaper than doing them on the CPU:
  the default stays. Of the layer's card work, the preludes (~10 ms of
  uploads on the title's queue) are what is left to try: a copy queue.
- `VICTORY_PRELUDE_SKIP=1` (`host.rs`, wrong on purpose): preludes record a
  texture's first upload only, never its refreshes. Runs preA/preB
  (standing, 4K, the game's own upscaler): 22.5 fps both, 44.5/44.4 ms, card 98-99%
  busy both. The preludes' ~10 ms in the timing run is mostly the timing
  mode's per-list cost (~38 us x 83); their uploads are off the card's
  critical path. First uploads already go on a copy queue of their own
  (`VICTORY_UPLOAD_AHEAD`, `texture/ahead.rs`). A copy queue for refreshes
  was not built. What bounds the frame is the title's own work on the card
  (~43 ms of commands): translated shaders' cost, not the layer's copies.
- Heaviest shaders' translations (2026-12-01, `cargo run -p victory-shader
  --release --example shaderdump -- <out> <containers>` with
  `VICTORY_HOST_WAVE=64 VICTORY_HOST_RDNA=1` as the game's runs on the
  RX 9060 XT; containers pulled from known-shaders.bin with the session
  scratchpad's extract.py; `dxc -dumpbin` for the host IR). Ten programs
  (lighting, screen probes, final gather, TAA, shadow masks): the host IR
  holds 1.6-1.9 real operations per console vector or scalar instruction
  (bitcasts, extractvalues, phis and branches not counted); no scratch
  arrays (no allocas), no wave emulation loops of note. The most common
  console instruction in every one is `v_mul_legacy_f32` (607-811 each);
  even in RDNA mode each multiply not proven safe keeps one compare and
  one select (`legacy_mul`, `rdna::LEGACY`): about 20% of the ALU
  operations of TAA2_Resolve, TiledLighting and GenerateShadowMasks. The
  earlier replay on an RX 7900 XTX had all RDNA float bits worth ~4%
  (0.4 ms of 18.4 for LEGACY). Scalar constant loads come out one dword
  per call (pass 64 merges them, measured worth nothing before).
  So the translation is not grossly slow; the card is: the RX 9060 XT
  has ~320 GB/s against the console's 560 GB/s, and these passes are
  gathers over screen-sized textures. Left to try: the legacy checks off
  as an upper bound (wrong where 0 meets an infinity or NaN), and less
  work (FSR at a lower render size).
- `VICTORY_RDNA_FLOAT=31` (`rdna::LEGACY_PLAIN`, wrong on purpose): every
  `v_mul_legacy_f32` and the like as a plain product. Runs plainW (warm-up:
  every shader translated again), plainA/plainB/plainA2 (standing, 4K, the game's own
  upscaler): normal 20.1 fps (facing the house), plain 7.9 fps (facing
  the lake), normal again from that same place 21.9 fps; card 97-100% busy
  in all; the picture with plain products looked right. So the checks are
  needed: where 0 meets an infinity the product turns into NaN, which shows
  nowhere but makes the card's work ~2.8x (loops running to their limit,
  most likely). The legacy checks stay; the translation of the heaviest
  shaders is not where the frame time is: the card is.
- Correction (2026-12-01): every run above from backreads3 on (dropA/B,
  gputime4, cmpA/B/C, preA/B, plainW/A/B/A2) ran without FSR: shot.ps1
  sets no `VICTORY_FSR_4K`, so the game used its own upscaler (2560x1440
  input). Only kbA/kbB had FSR Performance (passed by hand). Each A/B
  compared like with like, so the conclusions stand; the absolute frame
  times are those of the game's own upscaler.
- FSR Ultra Performance (`VICTORY_FSR_4K=ultra-performance`, new: AMD mode
  4, 1280x720 inside 4K). Runs fsrP/fsrU (standing, 4K, 2026-12-01):
  Performance 23.4 fps (17.9-25.8), 42.9 ms, card 97-98% busy; Ultra
  Performance 26.8 fps (26.1-27.4), 37.4 ms, card 87-88% busy, preparing
  25.5 ms. +14%, and the card is no longer the whole limit at 720p input:
  the CPU's side matters again there. Not in the launcher yet; the picture
  is the owner's call (shots fsrP-230.png / fsrU-230.png in the session
  scratchpad, different views).
