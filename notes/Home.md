# Northstar notes

An Obsidian vault (open the `notes/` folder as a vault). It is the first thing
an agent or a person reads before touching the code: what lives where, what
was found, what was tried and ruled out. Keep notes short and linked; put
the *why* here, not a copy of the code.

## Map

- [[Architecture]]: the crates and how a frame gets from the title to the screen
- [[GPU heap and textures]]: descriptor heaps, host slots, the texture pass
- [[Shader translation]]: console GFX10 code to DXIL, and its diagnostics
- [[Launcher]]: the Tauri launcher
- [[Rewrite]]: the plan to replace how the title's GPU memory reaches the card (issue #14)
- [[In-game overlay]]: F1 / F2 / F9
- [[Debug switches]]: the `VICTORY_*` switches used in investigations
- [[Working rules]]: what may and may not go in the repository

## Investigations

- [[Water scramble]]: bodies scramble with water in view, only below 4K output (open)
- [[Black sand]]: the ground by the water draws black (known issue, parked)
- [[Distant trees and shadows]]: trees and shadows only near the player, flicker (known issue, parked)
- [[In-game overlay#Freecam (shelved)|Freecam]]: shelved

## Conventions

- One note per subsystem or investigation; link with `[[name]]`.
- Investigations keep a dated log: what was tried, what it showed, what is
  ruled out. A ruled-out idea saves the next agent an afternoon.
- Never name the game; never paste anything taken from it (see
  [[Working rules]]).

- Known issue (reported 2026-11-30): in a crash the player's car shows
  damage that is not there (a wheel seen flying off, the car whole when
  looked at again). Not looked into; an F9 capture at the moment would
  show which draws.
