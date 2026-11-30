# Launcher

Tauri 2 + Vite + TypeScript, in `launcher/`.

- `src-tauri/src/main.rs`: settings, starting the game (`SETTINGS`, then the
  user's choices; every other `VICTORY_*` of the launcher's own environment
  is removed), `game_image` (splash, logo, icon read from the game folder as
  data URLs), `game_name` (from `MicrosoftGame.Config`).
- `src/main.ts`: views (games, mods, settings) with a page animation; the
  settings page is built from `SETTING_ROWS` (Display, Graphics,
  Performance), keyboard Q/E and arrows.
- `src/styles.css`: no scroll bars; the settings page's slanted wash.
- **Upscaler** (Graphics): Off, FSR 4 Quality / Balanced / Performance.
  Sets `VICTORY_FSR_4K` and `VICTORY_FIDELITYFX_DIR` when AMD's signed
  `amd_fidelityfx_upscaler_dx12.dll` (FidelityFX SDK v2.4.0,
  `Kits/FidelityFX/signedbin`, 57.7 MB) is in `%LOCALAPPDATA%\victory\fidelityfx`
  (never in the repo); forces the Series X profile and 3840x2160 output,
  which the emulator's FSR profile patches (`apps/victory/src/fsr_4k.rs`,
  retail build only). Without the DLL the game starts with its own
  upscaler. Needs an RDNA 4 card.
- **Crash diagnostics** (Performance, off by default): sets
  `VICTORY_D3D12_DRED=light`. It used to be always on; it turns on the
  texture book and indirect-draw notes (+512 MB of our own memory in 4
  minutes, frames 10-15% slower), so it is only for chasing a GPU crash. It also picks the diagnostics
  build (F9 captures); otherwise the launcher runs `targetelease`
  (about 10% faster).
- With no game path set: only the SET GAME PATH button; the sidebar says
  there is no game in the library; SETTINGS is hidden.
- Art: only `northstar-logo.png` and the owner's `background.jpg` are in the
  repo; the game's images are read from the user's game folder.

Run logs: `%LOCALAPPDATA%\com.zetsukae.northstarlaunchervi\play-*.log`.

Related: [[Working rules]].

- **Frame generation** (Graphics, since 2026-11-30): sets `VICTORY_FRAMEGEN=1`
  when an FSR 4 upscaler setting is on and AMD's
  `amd_fidelityfx_framegeneration_dx12.dll` (FidelityFX SDK v2.4.0,
  `signedbin`, 29.7 MB, signed by AMD) is beside the upscaler in
  `%LOCALAPPDATA%\victory\fidelityfx`. Off by default. See [[Debug switches]].

## Releases (since 2026-11-30)

Publishing a GitHub release tagged `vX.Y.Z` runs
`.github/workflows/release-launcher.yml`: Northstar's release build and
the installer are built on GitHub's Windows runner with the tag's version (put in `tauri.conf.json`
and `package.json` for the build only; `Cargo.toml` keeps its own, as
`Cargo.lock` records it), attested with GitHub's build provenance
(Sigstore), and attached to the release with its SHA-256, as
`Northstar-Launcher_X.Y.Z_x64-setup.exe` (GitHub turns spaces in release
file names into dots). The installer puts `victory.exe` beside the
launcher: a launcher built on GitHub looked for the repository's build
folder at the runner's path and found nothing on a player's PC (v0.1.0's
first installer). Only release builds bundle it: a launcher built from a
checkout keeps using that checkout's builds. Check one with
`gh attestation verify <file> --repo Zetsukae/Northstar`. Notes:
- The workflow runs from the tagged commit: tag a commit that has it
  (on `main`).
- Attestations need the repository public (or GitHub Enterprise Cloud).
- Not Windows code signing (Authenticode): that needs a certificate from a
  signing service; SmartScreen may still warn on a new installer.
- To build again for an existing release: run the workflow by hand with
  the tag.
