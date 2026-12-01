# Northstar Launcher

The desktop launcher for Northstar, by Zetsukae: a Tauri 2 application (TypeScript and
Vite for the interface in `src`, Rust in `src-tauri`). It keeps the path of the game's
executable the player chooses, starts Northstar on it with the settings chosen in the
launcher, and shows a splash while the game loads.
When Discord is running, Rich Presence shows the game while it is active and an idle
launcher status otherwise.
For the game icon badge, upload the icon as the `game_icon_v2` Rich Presence asset in
the Discord Developer Portal for the launcher application.

The interface is based on a launcher by
[NoOneCanSeeThruTheM00n](https://github.com/NoOneCanSeeThruTheM00n) (MIT, see `LICENSE`).

The launcher ships no game's name or artwork. The game's name, logo and splash are read
at run time from the folder of the game the player chose (its `MicrosoftGame.Config`,
`xbs_logo_480.png`, `xbs_logo_150.png` and `xbs_splash.png`). It is not affiliated with
or endorsed by any game's publisher.

## Run

Install Node.js and Rust (on Windows, the C++ build tools too), then:

```powershell
npm.cmd install
npm.cmd run tauri dev
```

## Linux

Northstar (`victory.exe`) is a Windows program: on Linux the launcher starts it through
a Proton found on the PC (Steam's own, or GE-Proton in `compatibilitytools.d`), chosen
in Settings > Compatibility ("Automatic" takes the newest). It runs in the launcher's
own prefix (`~/.local/share/com.zetsukae.northstarlaunchervi/proton`); the translated
shaders and the saves are kept in `~/.local/share/victory`, outside it.

Build `victory.exe` from Linux with [cargo-xwin](https://github.com/rust-cross/cargo-xwin)
(it fetches Microsoft's CRT and SDK), then the AppImage with it inside:

```bash
cargo xwin build --release -p victory --locked --target x86_64-pc-windows-msvc
cd launcher && npm ci
npx tauri build --bundles appimage --config \
  '{"bundle":{"resources":{"../../target/x86_64-pc-windows-msvc/release/victory.exe":"victory.exe"}}}' -- --locked
```

And the Flatpak, from the launcher built for Linux (`npx tauri build --no-bundle`), on GNOME's
runtime (`flatpak install --user flathub org.gnome.Platform//51`; no SDK needed):

```bash
launcher/flatpak/build.sh launcher/src-tauri/target/release/northstar-launcher-vi \
  target/x86_64-pc-windows-msvc/release/victory.exe Northstar-Launcher.flatpak
flatpak install --user Northstar-Launcher.flatpak
```

In the Flatpak the launcher sees the host's files and has the host run Proton
(`flatpak-spawn --host`): Proton, its Python and Steam are the host's. The saves and
shaders are the same `~/.local/share/victory` as the AppImage's.

Releases attach the same Flatpak and AppImage, built from the Windows job's `victory.exe`.
