# Rewrite: one copy of the title's GPU memory (started 2026-12-01)

Issue #14 proposes rewriting the compatibility layer. The owner decided to
start (2026-12-01). This note is the plan; it changes as the spikes answer.

## What stays

- `victory-loader`, `victory-pe`: the title's code runs natively. Not the
  problem.
- `victory-formats`: BCPack, detiling, texture layouts. Kept.
- `victory-shader`: the translator to DXIL. Kept, and extended (below).
- `victory-hle` modules other than memory and graphics. Kept.
- The launcher. Kept: it starts whichever layer is built.

What is replaced, beside the current code and behind a switch until it is
better: how the title's GPU memory reaches the card (`victory-gpu`'s
`shadow.rs`, `watch.rs`, `land.rs`, the window copies, the guards, the
copy-back), and in time the parts of `victory-gpu` built around them.

## The memory model, and why the issue's first idea cannot be it

The title maps its GPU memory itself: 64 KiB physical pages placed at
virtual addresses it chooses (135,840 mappings in a run, all but 6 a
single page; ~2.5 GB of the GPU data copied today lies in them). A buffer
the card reads must be contiguous for the card, and the pages behind a
contiguous title range are scattered. So "the card's memory, mapped for
the CPU" (Resizable BAR heaps, whose CPU address the driver picks) cannot
be the title's memory, and tile mappings into an opened heap remove the
device (`inplace.rs`). That is why today's layer copies.

The model that can work:

1. **The page pool is one committed section, opened as one heap.**
   `xmem` makes the pool with `SEC_RESERVE` today (`SEC_COMMIT` under Wine,
   so the title runs on a committed pool). `OpenExistingHeapFromFileMapping`
   takes a `SEC_COMMIT` section as a heap, without locking anything, and the
   title's views of it can come and go. One buffer over the whole heap
   gives the card every page at its offset in the section.
2. **Shaders translate addresses through a page table.** A buffer the
   title gives by address (descriptor base + offset) is read at
   `pool[table[address >> 16] + (address & 0xffff)]`. The table (title
   page -> section page) is kept by `xmem` as the title maps pages; the
   card reads it as a buffer. The translator emits this for buffer loads
   and stores (and global/flat accesses). The title's writes then land
   where the card reads, with nothing to copy and nothing to miss, and the
   card's writes land in the title's memory: no copy-back.
3. **What fixed-function hardware reads is gathered on the card.** Index
   buffers, root constant buffers and indirect arguments need contiguous
   addresses: a compute gather through the page table into scratch, on the
   card, right before the draw (GPU to GPU, not the CPU's memcpy).
4. **Textures stay host copies** (tiled layouts, formats): they change
   rarely, and their upload path exists. Render targets stay host
   resources.

Costs to measure before going on (the spikes):

- **Commit charge:** the pool committed whole (6.2 GB) at once. On the
  owner's PC 7.6 GB was left to commit at that moment in an earlier run.
- **Bandwidth:** the card reads the pool from the PC's memory over the bus
  (measured: 52 GB/s against 332 for its own; a dependent load 0.75 us
  against 0.23). What the card reads often may need a copy in its own
  memory after all: a cache, not the truth.
- **Shader cost:** a table lookup per buffer access.

## Milestones

- **M0, spikes (each a test of our own, no game data):**
  1. A `SEC_COMMIT` section opened as a heap, one buffer over it, views of
     its pages mapped at scattered addresses, the CPU writing through the
     views and a compute shader reading the same bytes through a page table
     (on the software adapter and the owner's card).
  2. The translator's buffer loads and stores through a page table, checked
     against the direct path on synthetic programs.
  3. A gather of scattered pages into a contiguous buffer for an index
     buffer and indirect arguments.
  4. Commit charge and bandwidth of the pool, measured on the owner's PC.
- **M1:** the title runs with the pool as a heap (`VICTORY_POOL_HEAP=1`),
  the old layer still doing the work: proves the commit charge in play.
- **M2:** the terrain's cull (the Black sand case) reads through the page
  table: Black sand gone or not decides the approach.
- **M3:** all buffer reads and writes through the table; the copies,
  guards and copy-back off. Menus, then the world.
- **M4:** performance on a par with today; then the old paths go.

## Log

- **2026-12-01** Plan written. Test before the decision: copying every
  refreshed range whole (`VICTORY_COPY_WHOLE=1`, with
  `VICTORY_LIGHT_REFRESH=0`) ran at ~1 fps (7 GB copied a frame), too slow
  to reach the beach: it did not answer whether Black sand is a missed
  write. `VICTORY_REFRESH_CHECK=1` (a sampled check, normal speed) still
  can.

- **2026-12-01 M0 spike 1 passes** (`inplace.rs`,
  `the_page_pool_is_one_heap_read_through_a_page_table`, run by name with
  `--ignored`): a `SEC_COMMIT` section of 16 pages; 8 single-page views of
  it mapped in a scattered order at consecutive addresses (pages 11, 3, 7,
  0, 14, 5, 9, 2); the section opened as one heap, one buffer over it; a
  compute shader reads all 131,072 words of the range through a page table
  and writes each back changed. The card read every word the CPU wrote
  through the views, the CPU read through the views every word the card
  wrote: on the software adapter and on the owner's RX 9060 XT, with the
  D3D12 debug layer on and no message. One copy, nothing copied, no tile
  mapping. Next: spike 2 (the translator's accesses through the table).

- **2026-12-01 M0 spike 2 passes** (`intersect_tests.rs`,
  `the_node_test_reads_title_memory_through_the_directory_into_a_pool_heap`):
  the translator already reads title memory by address through a page
  directory (`lower.rs` `memory()`: 64 KiB page -> copy and offset; root
  SRV `SLOT_MEMORY`, views from `USER_MEMORY_BASE`, faults to
  `SLOT_FAULTS`), used today only by the ray-tracing programs and never run
  on a card before. Pointing every entry at one view over a pool heap (a
  committed section opened as a heap), each page at its scattered place,
  the node test (descriptor of numbers over all memory, lowered without the
  tests' stand-in) matches the CPU reference on the owner's card and on
  WARP, data over two pages; with the directory naming the wrong pages 23
  threads differ (the control). So the translation side of the model
  exists for addresses the code computes (scalar loads by address, flat
  and global accesses, root views of spilled programs); what remains for
  M3 is to route buffer descriptors' accesses (`buffer()`, descriptors from
  tables) through the same directory when the pool is on.

- **2026-12-01 M0 spike 3 passes** (`inplace.rs`,
  `scattered_pages_are_gathered_on_the_card_for_fixed_function_reads`):
  what fixed-function hardware reads is gathered on the card, one
  `CopyBufferRegion` per run of a page from the buffer over the pool heap
  into a buffer of the card's memory. An index buffer of 40,000 dwords over
  three scattered pages arrives whole; dispatch arguments over two pages,
  gathered, drive an indirect dispatch of the 21 groups they say; 4 MiB
  over 64 scattered pages gathers in 0.17 ms on the owner's card (1.1 ms
  on WARP), submission and wait included. Debug layer on, no message.

- **2026-12-01 M0 spike 4** (`inplace.rs`,
  `the_whole_pool_committed_and_read_by_the_card`, no game running):
  - Committing the title's 6.1 GiB pool whole (`SEC_COMMIT`): made at
    once; the system's commit 18.0 -> 24.2 GB of a 72.8 GB limit (the
    owner's PC, large page file); no RAM, no working set until used.
  - **One heap opens at most 4095 MB** (`OpenExistingHeapFromFileMapping`
    refuses 4096 MB and more: 0x80070057). The pool is two sections then;
    the directory already names each page's view, so nothing else changes.
  - **Opening a section as a heap makes it all resident**: the working set
    went 41 -> 4,137 MB on opening a 4095 MB section (0.3-0.7 s for 3-4 GB),
    before anything was read. (The 256 MiB probe of 2026-11-30 saw no
    working set: at that size it went unnoticed or was lazy.) So the whole
    pool, 6.1 GB, would be held in RAM for the run, never paged out.
  - **The card reads the pool at 41-43 GiB/s** (PC memory over the bus)
    against 260-264 GiB/s from its own memory: 6.3x slower.

## M0 verdict (2026-12-01)

The model works: one copy, read and written by both sides through a page
table (spikes 1, 2), the fixed-function inputs gathered on the card
(spike 3, 0.17 ms for 4 MiB), the commit affordable on this PC. Two costs
decide whether it pays:

1. **RAM:** 6.1 GB of the PC's memory held for the run. Today the pool's
   pages are in RAM only while used (and Windows can page them out), and
   the copies of title memory take 4-5 GB (windows ~3.9 GB, snapshots,
   staging). The rewrite drops the copies and pins the pool: the net is
   unknown until we know how much of the pool the title really uses.
2. **Bandwidth:** what the card reads from the pool comes over the bus at
   ~42 GiB/s instead of ~260. Today the card reads host copies in the PC's
   memory too (shared windows, ~52 GB/s measured on 2026-11-26), so the
   frames that read title memory by the bus today change little; the
   copies that moved to the card's memory (`card` copies) would read
   slower, unless the hot data is cached on the card.

**Next, M1 (measurement in the real game):** the title runs with its pool
made `SEC_COMMIT` and opened as two heaps, the old layer still doing all
the work. It answers both open costs in play: how much of the pool is
resident anyway today (so what pinning really costs in RAM), whether the
game still starts and runs with the pool pinned on a 32 GB PC, and the
commit at that moment.

- **2026-12-01 M1 run** (`VICTORY_POOL_HEAP=1`: `xmem` makes the page
  pool committed sections of 4095 MB at most, `inplace.rs` opens each as a
  heap with a buffer over it and holds it; the old layer does the work).
  Runs poolHeapA/poolHeapB, standing: the title's physical pages came as
  four sections, 710, 185, 4,095 and 2,141 MB, all opened at the start
  (0.05-0.57 s each); the working set went from 0.7 to 9.0 GB at once.
  When the world loaded, a host list failed to close with E_OUTOFMEMORY
  (0x8007000E) and the run ended. Without the switch the PC had only
  0.7-2.3 GB free in the same scene (private 30 GB, 23 GB of it in RAM):
  7 GB that Windows can never page out does not fit beside today's copies
  on a 32 GB PC. The card's share of the PC's memory was not the limit
  (8.3 of 15.2 GB in use when it failed).

  **What follows:** pinning the WHOLE pool is out on this PC. Pin only
  what the card reads: the pool cut into small sections (say 64-256 MB),
  each opened as a heap when the card first needs a page of it, the rest
  left pageable as today. Today's copies cover about 2.5 GB of pool views
  (census of 2026-11-30), so the card's part of the pool is likely 2.5-3
  GB, against 3.9 GB of copies it would replace. That is M1b: measure how
  many sections the card really needs in play, still with the old layer
  working.

- **2026-12-01 M1b run** (`VICTORY_POOL_HEAP=2`: sections of 256 MB
  (`VICTORY_POOL_SECTION_MB`), each opened as a heap when the old layer
  first makes a host copy over one of its pages, `inplace::pool_touch`
  from `Shadow::new`). Run poolLazy, standing: the first section at the
  first copy, then all 29 (7.1 GB) within ~15 s of the world loading: the
  card reads pages in every part of the pool, so opening on demand opens
  all of it. The working set reached 28.3 GB (23 GB in the same scene
  without the switch) and a list failed to close with E_OUTOFMEMORY, as in
  M1.

## Verdict after M1/M1b (2026-12-01)

The pool model is sound in itself (M0), but on a 32 GB PC it cannot be
the memory model: a heap pins all of its section, sections cannot be
smaller than what one opening costs in time and objects, and the title
spreads what the card reads over the whole 6.1 GB pool. Pinning it leaves
the driver no room (two runs out of memory). A machine with 64 GB might
carry it; the owner's cannot, so it is not the base of the rewrite.

What stays useful from M0: the translator's page directory runs on a card
(spike 2), which keeps title memory read by address correct; and card-side
gathers are cheap (spike 3). The switches (`VICTORY_POOL_HEAP=1|2`) stay,
off, for a PC with more memory.

Related: [[Black sand]], [[Distant trees and shadows]], [[Water scramble]],
[[GPU heap and textures]], [[Debug switches]].
