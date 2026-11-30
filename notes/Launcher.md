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
- With no game path set: only the SET GAME PATH button; the sidebar says
  there is no game in the library; SETTINGS is hidden.
- Art: only `northstar-logo.png` and the owner's `background.jpg` are in the
  repo; the game's images are read from the user's game folder.

Run logs: `%LOCALAPPDATA%\com.zetsukae.northstarlaunchervi\play-*.log`.

Related: [[Working rules]].
