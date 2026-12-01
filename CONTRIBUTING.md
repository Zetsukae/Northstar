# Contributing to Northstar

Thanks for helping. This page says how to send a change so it can be
reviewed and merged without trouble.

## Branches

| Branch | What it holds |
|---|---|
| `development` | Day-to-day work. Every change lands here first. |
| `main` | What is ready to use. It only moves through a pull request from `development`. |

**Base your work on `development`, and open your pull request against
`development`, not `main`.** `development` is ahead of `main` most of the
time, so a branch made from `main` starts from older code and is more likely
to conflict. Starting from `development` means you build and test against
the latest work, and your change merges cleanly. `main` is updated from
`development` once a set of changes has been tried in play.

## Making a change

1. Fork the repository and clone your fork.
2. Turn on the commit hook once:
   ```powershell
   git config core.hooksPath .githooks
   ```
   It runs `cargo xtask policy --staged` on every commit, which checks it
   against the asset policy (see below).
3. Make a branch from the latest `development`:
   ```powershell
   git fetch upstream
   git switch -c fix/short-name upstream/development
   ```
   (`upstream` being this repository; `origin` your fork.)
4. Make your change. Keep one pull request to one fix or feature: small
   pull requests are reviewed and merged faster.
5. Build and test:
   ```powershell
   cargo build --locked --profile diag -p victory --features diagnostics
   cargo test --locked
   ```
   If you changed the launcher, also build it (`cd launcher`, then
   `npm install` and `npx tauri build`).
6. If `development` moved while you worked, bring your branch up to date
   before opening the pull request:
   ```powershell
   git fetch upstream
   git rebase upstream/development
   ```
7. Push to your fork and open a pull request **into `development`**.

## What a pull request should say

- **What was wrong or missing**, as a player would see it (for example
  "trees vanish at about 20 m"), and what your change does about it.
- **How you checked it:** the tests you ran, and what you saw in game,
  with the settings you used (console profile, resolution, upscaler,
  frame generation). Before/after numbers help for performance changes:
  say how you measured them.
- **Known limits:** anything it does not fix yet.

## Rules every change must follow

These are not negotiable; a pull request that breaks them cannot be merged.

- **Nothing from the game is ever committed:** no assets, shader code,
  dumps, captures, screenshots or logs that contain them. The commit hook
  (`cargo xtask policy`) catches part of this; the rest is on you. See
  [docs/asset-policy.md](docs/asset-policy.md).
- **Do not name the game** in code, comments, docs, notes or commit
  messages. Say "the title" or "the game".
- **No code copied from other projects** without a license that allows it
  and credit. Reading other emulators or forks for ideas is fine; write the
  code yourself.
- **No secrets:** no keys, tokens or personal paths in commits.
- **Respect the license:** contributions are under GPL-3.0-or-later, like
  the rest of the project ([LICENSE](LICENSE)).

## Where things are

- `notes/` is an Obsidian vault with what is known about the project:
  start at `notes/Home.md`. If your change teaches something (a cause
  found, a switch added, an idea ruled out), add it there too.
- `notes/Debug switches.md` lists the `VICTORY_*` switches and what each
  measurement found.
- `docs/architecture.md` is the long form of how the pieces fit.

## Submitting a mod

Mods live on their own branch, [`mods`](https://github.com/Zetsukae/Northstar-AMD/tree/mods),
which holds nothing else. The launcher's **Mods** page will list and
install what that branch's `index.json` lists; until it does, mods are
collected there so that they are ready for it.

To submit one, open a pull request against the **`mods`** branch (not
`development`), with your mod in a folder of its own. The branch's
[README](https://github.com/Zetsukae/Northstar-AMD/blob/mods/README.md)
says how a mod's folder is laid out (`mod.json`, `README.md`, `LICENSE`,
`files/`), and `python tools/check.py` there checks it, as CI does on every
pull request. Every mod is reviewed before it is merged.

What a mod must not hold, as everything in this repository (see the
rules above):

- files of the game, extracted, modified or converted, or of any other
  copyrighted work that is not yours, or anything taken from the
  console's system software. A mod that needs the game's files must make
  them on the player's PC from their own copy, and ship only its own work;
- programs, DLLs, scripts that run on their own, or archives;
- files over 25 MB, or more than 100 MB in all.

## Reporting a problem instead

Open an issue with: what you saw, what you expected, your GPU and driver,
the launcher settings you used, and the newest `play-*.log` from
`%LOCALAPPDATA%\com.zetsukae.northstarlaunchervi` (check it holds nothing
from the game before attaching it). Turn on **Crash diagnostics** in the launcher for GPU
crashes: it records where the crash happened.
