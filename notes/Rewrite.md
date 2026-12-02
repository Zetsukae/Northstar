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

## Route 2: the title's memory region by region (2026-12-02)

After the owner's pointer to the SandBar fork (VIctory-SandBar, GPL-3.0:
its design and findings are read, none of its code is taken). Its idea:
no one memory model for everything, but one per region of title memory,
chosen by how the title's CPU and the card use that region, each behind a
switch and measured. The heart of it: D3D12 **GPU upload heaps**, the
card's memory mapped for the CPU through resizable BAR, placed at the
title's own addresses, so the title's stores land in the card's memory and
nothing is copied, watched or compared there.

### This PC (probe `upload_heap_probe`, `inplace.rs`, 2026-12-02)

RX 9060 XT, Windows 11 build 26300: GPU upload heaps **offered**
(`D3D12_OPTIONS16`); 12 GiB of them made in 256 MiB heaps; CPU writes into
them **26 GiB/s**, CPU reads **0.02 GiB/s** (uncached over the bus: about a
thousandth of PC memory). So only memory the title's CPU does not read may
live there. The test binary's mapping landed at 0x240_4000_0000, above the
title's 2^40 window: `victory.exe` needs high-entropy address
randomisation off (`/HIGHENTROPYVA:NO`), as SandBar found, for the driver
to place heaps low.

### The regions (sizes from SandBar's census of the same title; ours to measure)

| Region | Size | Where it would live | CPU writes reach the card | GPU writes reach the CPU |
|---|---|---|---|---|
| Descriptor heap (lead of the 185 MiB reservation) | 38 MiB | PC memory, as now (the CPU reads it at every draw) | as now | as now |
| Write-combined part of it | 47 MiB | **GPU upload heap at the title's address** | the stores are the upload | the title does not read it |
| Cached back of it | 100 MiB | PC memory with a copy on the card, as now | as now | as now |
| Write-combined GPU pool | 1277 MiB | PC memory, mirrored on the card (the title's CPU reads it a lot) | one write-watch sweep per submission | not copied back, but a "coherent set" of blocks the CPU writes inside declared shader writes |
| GPU arena (16 GiB reserved, pages mapped in) | varies | PC memory with copies | from its writers' notices (DirectStorage, file reads, remaps, video) | the title does not read it back |
| Cached GPU memory the title reads back | varies | opened in place (`OpenExistingHeapFromAddress1`) | the card reads it in place | the card writes it in place: nothing to land |

### Steps (each a switch, off until measured; fps, card and PC memory, and the three open bugs)

1. **Census:** log every title allocation with its protection
   (`PAGE_WRITECOMBINE`, `PAGE_GRAPHICS_*`, the GPU bits) and size, to
   find these regions in our runs (`xmem.rs`).
2. **`/HIGHENTROPYVA:NO`** for `victory.exe`, and the probe repeated in
   it: heaps below 2^40.
3. **Card pools:** the write-combined 47 MiB as a GPU upload heap at the
   title's address (the heap made first, the PC parts reserved around it).
4. **Land in place** for cached read-back memory.
5. **Arena by notices**, then the **pool mirror**.

### Census of our runs (`VICTORY_MEMORY_CENSUS=1`, run census, 2026-12-02)

`modules/memcensus.rs`: every reservation, the commits in it and the
64 KiB pages mapped into it now, with the protection the title asked for
(the GDK's names). Standing in the world, after 4 minutes:

| Region | Size | Protection (the title's) | Now |
|---|---|---|---|
| CPU view of the physical pages, `0x1_0000_0000` | 24 GB reserved | CPU rw cached, no GPU (0x4), mappable | 2,018 MB mapped (365k mapping calls) |
| GPU arena, `0x7_0000_0000` | 24 GB reserved | no access (0x801), graphics | 2,989 MB mapped (345k calls): the GPU's page mappings |
| Page pool, `0xe1c800000` | 6,236 MB | CPU rw cached, GPU rw, non-coherent (0x2004), mappable | all mapped, in 2 calls |
| Write-combined pool, `0xfa6400000` | 3,378 MB | CPU rw **write-combined**, GPU rw (0x2404), mappable | all mapped (108k calls: streaming) |
| Write-combined buffers, `0xd49400000` | 2,199 MB | CPU rw **write-combined**, GPU rw (0x2404), committed | |
| Coherent ("onion"), three reservations | 1,172 + 596 + 563 MB | CPU rw cached, GPU rw **coherent** (0x22004) | |
| 32-bit reservation, `0x91f0000` | 185 MB | reserved; its pages mapped in 10 calls | in place already (renderer port 1) |
| Small: cached GPU rw 32 + 19 MB, CPU-only 20 + 13 MB, a 64 KiB write-combined GPU-uncached block (fences) | | | |

Reading it for route 2: write-combined memory is what the GDK says the
CPU writes and does not read: 5.6 GB of it here (the 3.4 GB pool and
2.2 GB of buffers), against SandBar's 47 MiB in GPU upload heaps. Their
finding that the title's CPU reads its write-combined pool a lot (its
streaming thread ran six times longer from the card's memory) says the
GDK's word is not enough: the next step measures which of these regions
the title's CPU actually reads, before any is placed on the card.

### What the CPU touches, by region (`VICTORY_CPU_READS=1`, run cpureads4, 2026-12-02)

`cpureads.rs`: from 90 s on, each second 64 random committed 4 KiB pages
per region are taken out of the working set (`VirtualUnlock`) and a second
later `QueryWorkingSetEx` says which came back (a touch: the title's CPU,
the kernel's I/O, or our own copies). Where the region has a write watch
and the page was not yet written, its bit says whether the touch wrote.
(A first version put guard flags on sampled pages: it crashed the title
three times, at its first second of sampling, a write fault in a store
renderer port 2 patched; guard flags meet the layer's own write guards.)
Standing at the house, 3 minutes of samples, share of sampled pages
touched within one second:

| Region | Touched | Of the watched ones: written / read only |
|---|---|---|
| Page pool, 6,236 MB (cached, GPU rw, mappable) | **0.0%** | not watched |
| Coherent, 563 MB | **0.0%** | 0.0% / 0.0% |
| Cached GPU rw, 32 MB and 18 MB | **0.0%** | 0.0% / 0.0% |
| Write-combined pool, 3,378 MB (mappable) | 1.0% | not watched |
| Write-combined buffers, 2,199 MB | 1.5% | 0.2% / **1.0%** |
| Coherent, 1,172 MB | 17.7% | 0.1% / 2.4% |
| Coherent, 596 MB | 18.3% | 0.0% / 0.0% (most pages already written) |
| CPU view of the physical pages, 24 GB | 4.7% | not watched |
| GPU arena, 24 GB | 4.1% | not watched |
| 32-bit reservation, 185 MB (descriptor heap) | 30.8% | not watched |

Reading it:

- The CPU leaves the **6.2 GB page pool** alone while standing, but it is
  made of physical pages the title also maps at other addresses (its CPU
  view at 0x1_0000_0000 is touched): memory of a GPU upload heap cannot be
  mapped twice, so the pool takes the mirror route, not a heap.
- The **563 MB coherent** reservation and the small cached GPU regions are
  not touched at all, and they are plain committed memory: the first
  candidates for GPU upload heaps at the title's address.
- The **write-combined buffers** are read: about 1% of their pages a
  second (whose code, ours or the title's, this cannot tell). In the card's
  memory each read costs a thousand times more: not a candidate as they
  are.
- Only standing; a drive streams more.

### Step 3, first card pool (`VICTORY_CARD_POOL=563`, `cardpool.rs`, 2026-12-02)

`victory.exe` is now linked with `/HIGHENTROPYVA:NO` (`apps/victory/build.rs`;
the PE flag checked off). The title's 563 MB coherent reservation (the
census's `0xdd2c00000`, untouched by the CPU) is made as a GPU upload heap:
the driver mapped it at `0xe5eb00000`, inside the title's 2^40 window, and
the title got that address. Buffers and windows in it are buffers placed in
the heap (the in-place path port 1 uses), so nothing is copied, tracked or
compared there. Runs poolA (without) and poolB (with), back to back,
standing at the house, the last 30 world seconds:

| | Without | With the pool |
|---|---|---|
| fps | 22.1 | 22.7 |
| ms a frame | 45.8 | 44.0 |
| preparing | 28.9 ms | 27.3 ms |
| copies | 9.6 ms | 8.1 ms |
| PC memory, private | 29,976 MB | 29,307 MB |
| the card's memory in use | 11,926 MB | 11,946 MB |

The same picture in both; no crash. A small gain, as expected with the
card ~98% busy; the point is the model: it works on this PC. Next
candidates: the small cached GPU regions (32 and 18 MB); the 596 MB
coherent one is touched (18%) and needs a closer look.

### The small regions too (`VICTORY_CARD_POOL=563,32,18`, 2026-12-02)

Pools are now matched by whole MiB (18.75 MB counts as 18) and only for
memory shaders may write (`PAGE_GRAPHICS_READWRITE`), so CPU-only memory of
the same size never becomes one. All three made: 563 MB at `0xeb6b00000`,
18 MB at `0xe2f40000`, 32 MB at `0x1152040000`. Runs pool0 / pool3
(standing, the last 30 world seconds): 23.5 / 23.4 fps, preparing 29.3 /
29.0 ms, copies 10.1 / 9.6 ms, private memory 30,049 / 29,631 MB; the same
picture. The small ones add nothing measurable.

**Found on the way:** without high-entropy randomisation Windows puts our
own DLLs and heaps below 4 GiB, and in two runs the title's 185 MB 32-bit
reservation was refused ("not enough memory resources"; the title stopped
on a breakpoint two seconds in, with or without pools). `victory run` now
holds 768 MB below 4 GiB from its first moment and gives it back at the
title's first request for 32-bit memory (`xmem::hold_low_space`); held at
`0x20000000`.

### The 596 MB coherent region: read by the CPU (run cpureads5, 2026-12-02)

The probe now keeps each sampled page's bytes when it picks it and
compares them when the page came back: changed is a write, unchanged a
read (or a write of the same values). Shares of sampled pages a second:

| Region | Touched | Bytes changed | Unchanged (read) |
|---|---|---|---|
| Coherent 596 MB | 20.3% | 10.9% | **9.4%** |
| Coherent 1,172 MB | 19.1% | 6.1% | 13.0% |
| Coherent 563 MB, 32 MB, 18 MB (the pools' regions) | 0% | 0% | 0% |
| Write-combined buffers 2,199 MB | 1.5% | 0.9% | 0.6% |
| Write-combined pool 3,378 MB | 1.2% | 0.7% | 0.6% |
| 32-bit reservation 185 MB | 30.7% | 20.0% | 10.7% |

The 596 MB region is "onion" memory, made for the CPU to read the GPU's
results, and it does: ~9% of its pages a second. It stays in PC memory.
(Since this version the write-watch column reads 79-100% written, untouched
pages included: reading a page for the compare seems to set its bit. Only
the compare is to be read now.)

So the card pools stand at 563 + 32 + 18 MB. What is left of route 2 is
the regions the CPU reads in part (the write-combined pool and buffers):
a mirror on the card with one sweep per submission, as SandBar does for
its pool, not a heap.

### Before the mirror: what the write-combined regions cost now (run pool0, 2026-12-02)

The copy statistics by range (`copied from ...`, per frame, standing):
the busiest range of the write-combined buffers, 90 MB at `0xd6b610000`,
is asked for 5.4 times a frame, 514 MB asked, **0.49 ms** of copying; the
write-combined pool's busiest views (`memory 0x40000`) 0 to 0.7 ms each.
Most refreshes find nothing new. Together perhaps 2-3 ms of the ~10 ms of
copies a frame, on the CPU's side, while the card is ~98% busy. A mirror
(SandBar's pool route: a reserved buffer on the card, tiles committed on
first use, one write-watch sweep and one batched upload a submission,
textures over the pool detiled from it, no copy-back but a coherent set
for blocks the CPU writes inside declared shader writes) is several days of
work for that: held until the card is no longer the limit, or until a bug
traced to a stale copy in these regions asks for it.

What it should buy here: the card is ~98% busy, so less CPU work alone
will not show in the frame rate; less of the card's time on our copies
and compares (~15 ms in the timing run), less PC memory, and fewer
places for a stale copy (the class of Black sand, if the loop limits are
not all of it).

Related: [[Black sand]], [[Distant trees and shadows]], [[Water scramble]],
[[GPU heap and textures]], [[Debug switches]].
