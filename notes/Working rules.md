# Working rules

- **Nothing from the game is ever committed** (RULE #1): no assets, shader
  code, dumps, captures, screenshots. `.gitignore` and `cargo xtask policy`
  (an allowlist, run by the pre-commit hook) enforce part of it.
- **Never name the game** in code, comments, docs, notes or commit messages.
  The launcher reads its display name from the game's `MicrosoftGame.Config`
  at run time.
- `docs/gdkx/` holds the console SDK docs the owner supplied: git-ignored,
  read them for console API semantics, never commit them.
- Other projects (e.g. upstream forks) are for ideas only: no copied code.
- Test launches run at 4K (`VICTORY_OUTPUT=3840x2160`). The owner plays in
  them: ask them to stay off the keyboard first, and never close a game
  someone else started.
- Commit on the working branch; push or open PRs only when asked.

See also [[Debug switches]], [[Home]].

## Branches (since 2026-11-30)

- `development`: day-to-day work; every change is committed and pushed
  there.
- `main`: what is ready. It moves only through a pull request from
  `development`, merged when the owner says so.
- Outside fixes: pull requests against `development`.
