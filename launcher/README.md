# Northstar Launcher VI

The desktop launcher for Northstar, by Zetsukae: a Tauri 2 application (TypeScript and
Vite for the interface in `src`, Rust in `src-tauri`).

The interface comes from NoOneCanSeeThruTheM00n's
[FakeGTAVILauncher](https://github.com/NoOneCanSeeThruTheM00n/FakeGTAVILauncher)
(MIT, see `LICENSE`). Its second application, which played videos in place
of a game, and the logic that installed and started it are removed. The
buttons are still there and answer that the launcher is not connected to
Northstar yet.

It is not affiliated with, endorsed by, or connected to Rockstar Games or
Take-Two Interactive. The names and artwork in `src/assets` belong to their
owners and are placeholders to replace.

## Run

Install Node.js and Rust (on Windows, the C++ build tools too), then:

```powershell
npm.cmd install
npm.cmd run tauri dev
```
