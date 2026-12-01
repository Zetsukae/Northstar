# Northstar mods

This branch holds the mods the Northstar launcher will offer. It has
nothing else: Northstar's code is on `development` and `main`.

The launcher's **Mods** page will read [`index.json`](index.json) from
this branch and install the mods it lists. Until that page is ready, the
mods are collected here.

## Submitting a mod

1. Fork the repository, and make a branch from `mods` (not `development`):
   ```powershell
   git fetch upstream mods
   git switch -c mod/your-mod-id upstream/mods
   ```
2. Add your mod in a folder of its own, `mods/<id>/`, laid out as below.
3. Add it to `index.json` (same id, name and version as its `mod.json`).
4. Check it: `python tools/check.py`.
5. Open a pull request against the **`mods`** branch.

Each mod is reviewed before it is merged.

## A mod's folder

```
mods/<id>/
  mod.json      what the mod is (below)
  README.md     what it does, how to use it, screenshots if it changes what you see
  LICENSE       the license you publish it under
  files/        what the mod installs
```

`<id>` is lowercase letters, digits and dashes, and does not change
between versions.

`mod.json`:

```json
{
  "id": "your-mod-id",
  "name": "Your mod",
  "version": "1.0.0",
  "author": "Your name",
  "description": "One line on what it does.",
  "license": "MIT",
  "northstar": "0.1.0",
  "files": ["files/..."]
}
```

- `northstar`: the Northstar version you tested it with.
- `files`: every file under `files/`, as paths from the mod's folder.

## What a mod must not hold

- **Anything from the game**: its files, extracted or modified, textures,
  models, sounds, text, or anything made by converting them. Also nothing
  from the console's system software, nor any other copyrighted work that
  is not yours. A mod that needs the game's files must make them on the
  player's PC from their own copy, and ship only its own work.
- **Programs**: executables, DLLs, installers or scripts that run on
  their own. Mods that need code will be possible once the launcher has a
  way to load them safely; until then such a mod is not accepted.
- **Archives** (zip, 7z, rar): put the files themselves in `files/`.
- **Large files**: at most 25 MB a file, 100 MB a mod.

Pull requests that break these rules are closed. `tools/check.py` (run by
CI on every pull request) catches what it can; the review catches the rest.
