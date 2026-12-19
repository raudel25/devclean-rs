# Changelog

All notable changes to this project are documented here. The format is based
on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## [Unreleased]

### Changed

- Building devclean needs Rust 1.100 or newer (it needed 1.85). The
  dependencies are updated: ratatui 0.30, walkdir 3, plist 1.10.

## [0.2.0] - 2026-12-18

### Added

- `devclean -i [paths]`: an interactive interface in the terminal to choose
  what to delete, path by path or by repository, changing the level with
  `1` `2` `3`; `-n` for a dry run, `--level` to start at another level.
- `--json` on `report`, `light|build|all`, `worktrees`, `xcode` and
  `toolchains`: the result as JSON, with the status of each path (`freed`,
  `would_free`, `kept`, `skipped`, `stale`, `failed`) and why it was not
  deleted.

### Changed

- Deleting goes through one module (`clean`), which checks the safety rule
  again right before deleting each path, so a plan that went stale (a path
  that stopped being ignored after the scan) cannot delete it.

## [0.1.0] - 2026-12-17

### Added

- `devclean report [paths]`: what can be reclaimed, by repository and
  category, at level `all`; never deletes. It is the default command.
- `devclean light|build|all [paths] [-n]`: deletes what projects regenerate,
  found anywhere under the paths by their marker files: Flutter, Node (Next,
  Nuxt, SvelteKit, Astro, Angular, Vite...), Rust, .NET (C#, F#, VB), Python
  (pip, Poetry, Pipenv, tox, Jupyter), Maven, Gradle (Java, Kotlin, Android),
  Scala, CMake (C/C++), Swift, CocoaPods, Elixir, Haskell, Zig, PHP, Ruby,
  Unity, Godot and LaTeX. A path is deleted only if git ignores it and tracks
  nothing inside it; projects outside git are never touched.
- `devclean toolchains`: the toolchains in effect, their marker files and
  what each level deletes.
- Toolchains are TOML files: your own in `~/.config/devclean/toolchains/`,
  `disable` and `[[toolchain]]` in `~/.config/devclean/config.toml`, and per
  repository in `.devclean.toml`. Rules that could match more than
  regenerable files are refused.
- `devclean toolchains new NAME --marker M [--light P] [--build P] [--deps P]`,
  `add FILE`, `remove NAME` and `check FILE [--on DIR]`: create, install,
  uninstall and try your toolchains without editing files by hand.
- `toolchain.schema.json`: a JSON Schema of toolchain files, so editors
  (Even Better TOML in VS Code) complete and check them.
- `devclean worktrees [paths] [-n] [--force]`: removes the extra git
  worktrees of each repository, skipping those with uncommitted changes
  unless `--force`.
- `devclean xcode [light|build|all] [-n] [--archives] [--older-than DAYS]`
  (macOS): orphaned and regular DerivedData, simulator caches and logs,
  SwiftUI previews, device logs, documentation cache, device support of older
  OS versions, unavailable simulators and, only when asked, old archives
  (the newest of each app is always kept).
