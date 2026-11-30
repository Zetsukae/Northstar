# GPU heap and textures

Code: `crates/victory-gpu/src/descriptor/host.rs` (`HostHeap`), the texture
pass `heap_textures` in `draw.rs`, host copies in `resource.rs` and
`texture.rs`.

## Slots

- The title writes view records into its heap; each host slot remembers
  which record (`key` = generation << 32 | index) it was made from (`made`).
- `HostHeap::mirror(index, handle, for_draw)` makes a slot. With
  `for_draw = false` a placed texture with no host copy yet is left for later
  (slot null until a draw reads it, or the texture pass makes it).
- `queue_texture` queues a slot for the texture pass; the pass uploads the
  title's bytes into the host copy and then shows the slot.
- "Show after" (`VICTORY_SHOW_AFTER`): a new texture is shown only once its
  upload has run, through a flip (`texture_slots_flip`); until then the
  slot shows a neutral texture.
- `HostHeap::audit` (`VICTORY_HEAP_AUDIT`, default 8192 slots a frame) walks
  the heap and remakes placed texture views the host has not made from
  their current record. Since 2026-11-29 a slot whose host copy the title
  has filled is made at once (as for a draw); see [[Black sand]].

## Gotchas

- Placed textures stream: the title views them from the first level it has
  (`view_levels=3+6` in a slot listing), and maps more later.
- Buffer views are made only when read, on purpose (millions of them).

Related: [[Architecture]], [[Debug switches]].
