# Shader translation

Code: `crates/victory-shader` (`gfx10/` decodes, `io.rs` finds inputs and
interpolations, `emit/lower.rs` writes DXIL).

## Reading a shader

```
target\diag\victory.exe shader-info "<game folder>" --disasm > disasm.txt
```

Writes every container (several GB); grep the 16-digit hash a run's log or a
capture names. The header lists root parameters, used resources, PS inputs
and `input_addr` (SPI_PS_INPUT_ADDR: bit 1 perspective centre, 8-11
position x/y/z/w, 12 front face).

`translate --warm <file of hashes> <shaders archive>` translates just those
into the cache: a quick way to check what a translator switch changes
(compare the new cache file's size).

## Known differences

- Pixel-shader quad swizzles (`ds_swizzle` quad_perm, DPP quad_perm) go
  through `WaveReadLaneAt`, which reads nothing defined from helper lanes;
  only mesh shaders use quad reads (`quad_pick`).
- Pixel discards: `v_cmpx` into EXEC removes lanes; a lane that ends without
  its final export is discarded.

Related: [[Debug switches]] (`VICTORY_KEEP_AT`, `VICTORY_DROP_AT`).
