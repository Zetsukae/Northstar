# Architecture

The long form is `docs/architecture.md`. In short: the title's x86-64 code
runs unchanged in our process; we supply the platform under it.

| Crate | Role |
|-------|------|
| `victory-loader` | maps, binds and starts the title image |
| `victory-hle` | console APIs; also the [[In-game overlay]] (`src/overlay*`) |
| `victory-gpu` | the console's D3D12 objects, lists and GPU memory on host D3D12 |
| `victory-shader` | console shader containers to DXIL ([[Shader translation]]) |
| `victory-formats` | texture layouts, detiling, BCPack, audio |
| `victory-pipeline`, `victory-game` | converters, cache, title-specific formats |
| `apps/victory` | command line: `run`, `shader-info --disasm`, `translate --warm` |
| `launcher/` | [[Launcher]] |

## A frame, roughly

1. The title records console command lists; `victory-gpu` replays them on
   host lists (`draw.rs`, `list.rs`, `indirect.rs`).
2. Pipelines: shaders are translated when the title creates a pipeline
   (`pipeline.rs`, `pipeline/host.rs`), cached in
   `%LOCALAPPDATA%\victory\cache\shaders`; the pipeline book
   (`cache\pipelines\known-*.bin`) lets later runs build them early.
3. Resources: the title's descriptor heap is mirrored into host heaps
   ([[GPU heap and textures]]); textures it places in its own memory get
   host copies, uploaded by the texture pass.
4. Deferred shading: G-buffer (albedo f27, normals f28, f34; depth f19,
   reversed Z, test "greater or equal"), then lighting, TAA, post.

## Where to look

- Frame captures: [[Debug switches]] (`VICTORY_CAPTURE`, F9).
- Diagnostics-only code is behind the `diagnostics` feature
  (`cargo build --profile diag -p victory --features diagnostics`).
