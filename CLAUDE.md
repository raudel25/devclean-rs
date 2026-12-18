# devclean-rs

`devclean`, a command line tool that reclaims disk space from developer
projects (Flutter, Node, Rust, .NET, Python, Java/Kotlin, C/C++, Swift and
more; see `src/toolchains.rs`) and from Xcode, deleting
only what the toolchains regenerate. It started as a port of a bash script
(`clean.sh`) and aims to replace tools like DevCleaner for Xcode and kondo.
It supports macOS and Linux only (`lib.rs` refuses other targets).

## Commands

```sh
cargo build
cargo test                            # unit tests and tests/ (throwaway git repos, fake ~/Library)
cargo run -- report ~/MyProjects      # what can be reclaimed; never deletes (the default)
cargo run -- build -n ~/MyProjects    # dry run of a level: light, build or all
cargo run -- worktrees -n ~/MyProjects
cargo run -- toolchains               # the table of toolchains and their paths
cargo run -- xcode                    # Xcode report (macOS); `xcode build -n`, `--archives`
```

Never run a level or `worktrees` without `-n` on the user's real directories,
or `xcode <level>` without `-n`, unless the user asks: it deletes.

## Layout

```
src/
  main.rs       CLI (clap): subcommands, path resolution, exit codes
  commands.rs   report, clean, worktrees and xcode: what they print and delete
  toolchains.rs the table: each toolchain's marker files and its paths per level
  scan.rs       parallel walk: markers -> projects, .git -> repos, __pycache__;
                skips what the projects it found generate
  projects.rs   candidates(toolchain, dir, level): expands the table's patterns;
                plan(): sizes, safety and grouping by repository
  git.rs        the safety rule (check-ignore + ls-files) and worktrees
  xcode.rs      Xcode data and its rules; simulators through xcrun simctl
  fsutil.rs     disk usage (allocated blocks, hard links once), human sizes, paths
  level.rs      Level: light < build < all
tests/
  projects_test.rs   detection, safety rule and the binary on temp git repos
  xcode_test.rs      Xcode rules on a fake ~/Library (runs on Linux too)
```

## Safety rules

These are the point of the tool; a change that weakens one needs a test and
the user's agreement.

- A project path is deleted only if git ignores it and tracks nothing inside
  it (`git::safe_to_delete`). Projects outside a git repository are reported
  but never touched, at any level.
- `report` and `-n` never delete. The default command is `report`.
- The scan never descends into build output, dependencies, hidden
  directories, bundles (`.app`, `.xcarchive`...) or system directories, and
  stays on one file system. A candidate inside another is dropped.
- Lock files are never candidates.
- Worktrees with uncommitted changes are skipped unless `--force`; branches
  are always kept.
- Xcode: archives are only deleted with `--archives`, only when older than
  `--older-than` (365 days), and the newest of each app is always kept (they
  hold the dSYMs of released builds). Device support keeps the newest OS of
  each platform. Simulators are deleted with `xcrun simctl`, not from disk.

## Adding a toolchain

Toolchains are data, in `TOOLCHAINS` (`src/toolchains.rs`):

1. Its markers (a file name, `*.ext`, or a path below the project such as
   `ProjectSettings/ProjectVersion.txt`) and its rules: `light(..)`,
   `build(..)` or `deps(..)` with a path relative to the project (one `*` per
   segment at most). A path at a lower level inside one of a higher level is
   dropped automatically.
2. The scan skips the single-segment paths of the projects it finds, so they
   need nothing else. A directory that holds other people's projects in any
   toolchain goes in `PRUNE_NAMES` (`scan.rs`).
3. A test in `tests/projects_test.rs` with a project of that toolchain,
   including something it must keep.
4. The table in `README.md` (the output of `devclean toolchains`).

Never add a rule for a name that can hold user data or secrets (`.env` is a
file of secrets; a virtualenv called `env` needs `requires: pyvenv.cfg`).

Data outside projects (global caches such as `~/.cargo/registry`, Gradle,
pub-cache, simulator runtimes) goes in its own module like `xcode.rs`, with
its own rule, never through the git rule.

## Branches, CI and releases

- `develop` is the working branch. `main` only receives releases.
- `.github/workflows/ci.yml`: build and tests on Linux and macOS, on every
  push (except `main`) and on every pull request. It is also called by the
  release workflow.
- `.github/workflows/release.yml`: on every push to `main`, if the version in
  `Cargo.toml` has no tag yet, it runs the tests, builds the `devclean` binary
  for Linux (x86-64) and macOS (ARM64) in `--release`, and publishes the
  GitHub release `vX.Y.Z` with those packages (tar.gz) and the notes of that
  version from `CHANGELOG.md`.
- To release, use the `/release` skill (`.claude/skills/release/`) or
  `scripts/release.sh <major|minor|patch|X.Y.Z> [--dry-run]` from a clean
  `develop` in sync with origin. The script bumps the version, dates the
  changelog, runs the tests, merges `develop` into `main` and pushes both.
  Always confirm with the user before running it without `--dry-run`.
- Keep `## [Unreleased]` in `CHANGELOG.md` up to date as changes land: it
  becomes the release notes.

## Conventions

- Error messages are plain sentences without a final period, e.g.
  `/no/such/dir does not exist`, printed as `devclean: <message>` with exit
  code 2. Tests assert them exactly.
- Every rule that deletes something gets a test, plus a test of what it must
  keep (a path that is not ignored, a dirty worktree, the newest archive):
  keeping too little matters more than reclaiming too little.
- Tests never touch the real home: they use temp directories, and the Xcode
  functions take the `Library` directory as an argument.
- Keep it working on Linux: macOS-only code is behind `cfg!(target_os =
  "macos")` at the command level, and its rules stay testable on Linux.
- Commit messages are short and lowercase, describing the change.
- Record user-visible changes in `CHANGELOG.md`.
