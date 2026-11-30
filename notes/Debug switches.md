# Debug switches

Diagnostics build: `cargo build --profile diag -p victory --features diagnostics`
(`target\diag\victory.exe`; the launcher prefers it over the release build).
The launcher passes only its own settings, so a test with other switches is
started from a script that sets them (copy the launcher's settings).

## Frames

| Switch | Effect |
|--------|--------|
| F9 in game | saves the next three frames to `%LOCALAPPDATA%\victory\captures` |
| `VICTORY_CAPTURE=<dir>` | saves presented frames (powers of two, or `VICTORY_CAPTURE_FRAMES=a,b`); the folder must exist |
| `VICTORY_DUMP_TARGETS=1` | also every render target of those frames |
| `VICTORY_LIST_SLOTS` | slot lines (`~slot`) in `frame-N-ops.txt` for those pixel shaders (the terrain's are always listed) |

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
