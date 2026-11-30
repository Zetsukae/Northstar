# In-game overlay

Code: `crates/victory-hle/src/overlay.rs` (+ `overlay/clock.rs`,
`overlay/camera.rs`). A layered, click-through popup over the title's
window; keys come through the hooked window procedure.

- **F1**: FPS | ms, top left (`victory-gpu` `meter.rs`).
- **F2**: cheat menu: time of day, freeze time, water reflections, FPS
  counter. While it is open the title gets no keys.
- **F9**: capture the next three frames (diagnostics builds); see
  [[Debug switches]].

The clock: the shown copy is rewritten from a block in the title's image
every frame; writing that block works (found with a hardware write
watchpoint). Offsets live in `clock.rs` and are checked before use.

## Freecam (shelved)

Hooking the camera setter and its blocks changed the blocks but not the
picture; the matrix the renderer uses was not found. Tools remain in
`camera.rs` behind the switches `VICTORY_CAM_SCAN`, `VICTORY_CAM_LIFT`
and `VICTORY_CAM_CENSUS`.
