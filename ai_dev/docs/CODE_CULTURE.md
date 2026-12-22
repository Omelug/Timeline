# Code Culture

Working conventions for AI/coding agents in this repository.

## "pokračuj v práci"

When the user writes **"pokračuj v práci"** ("continue working"), take items from
[`doc/TODO.txt`](../../doc/TODO.txt) and implement/fix them. When an item is done,
move it from `doc/TODO.txt` to [`doc/TODO_DONE.txt`](../../doc/TODO_DONE.txt) (before
committing).

## Commits

You may create git commits, but carefully:

- prefer small, focused, logical commits;
- for multi-step work, split it into reviewable steps;
- do not commit a broken build; run relevant tests/format/lint first;
- update docs and the TODO files as part of the change.

## Specification contradictions

If you find a contradiction or ambiguity in the specification or documentation,
point it out explicitly instead of silently picking one interpretation.

## Repeated tasks → MCP

If you find yourself doing something repeatedly, propose an MCP server/tool that
would make it easier next time (and configure it if appropriate).

## Code structure

- Keep files small and split them by logical units.
- A file over 1000 lines requires a justification in `ai_dev/docs/`.
- Avoid magic numbers — use named constants with meaningful names.

## Documentation

- Keep docs up to date with the code; do not let `ai_dev/docs/` (or user-facing
  `README.md` / plugin READMEs) lag behind behavior or architecture changes.

## RustRover MCP and TODO workflow

- Use the RustRover MCP (configured as the `rust` MCP server) to inspect the code
  and find errors/warnings.
- Add discovered bugs/issues to `doc/TODO.txt`.
- Move resolved items from `doc/TODO.txt` to `doc/TODO_DONE.txt` before committing.

## Nix

- This repo provides a Nix dev shell (`flake.nix`) with `rustup`, `wasm-bindgen`,
  Wayland/X11 libraries etc. Use `nix develop` or the configured Nix MCP server
  (`develop`/`run` tools) when a command needs the dev shell.
