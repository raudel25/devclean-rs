# devclean-rs

`devclean`, a command line tool that reclaims disk space from developer
projects (Flutter, Node, Rust, .NET, Python, Java/Kotlin, C/C++, Swift and
more; see `toolchains/*.toml`) and from Xcode, deleting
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
cargo run -- toolchains check f.toml --on dir   # validate a toolchain file, dry run with it
cargo run -- xcode                    # Xcode report (macOS); `xcode build -n`, `--archives`
cargo run -- -i -n ~/MyProjects       # the interactive interface, as a dry run
cargo build --no-default-features     # without the interactive interface
```

Never run `-i`, a level or `worktrees` without `-n` on the user's real directories,
or `xcode <level>` without `-n`, unless the user asks: it deletes.

## Layout

```
build.rs        embeds toolchains/*.toml in the binary
toolchain.schema.json   JSON Schema of toolchain files, for editors (#:schema)
toolchains/     the built-in toolchains, one TOML file each
src/
  main.rs       CLI (clap): subcommands, path resolution, exit codes
  commands.rs   report, clean, worktrees and xcode: what they print (text or --json)
  clean.rs      the only module that deletes: checks the safety rules again
                right before deleting; returns an Outcome (status, reason)
  toolchains.rs toolchain files: parsing, validation (PROTECTED, check_pattern)
                and the Registry (built in < user config < .devclean.toml)
  scan.rs       parallel walk: markers -> projects, .git -> repos, __pycache__;
                skips what the projects it found generate; applies .devclean.toml
  projects.rs   candidates(toolchain, dir, level): expands the table's patterns;
                plan(): sizes, safety and grouping by repository
  git.rs        the safety rule (check-ignore + ls-files) and worktrees
                (Scan::main_repos in scan.rs: where to look for them)
  xcode.rs      Xcode data and its rules; simulators through xcrun simctl
  tui/          `devclean -i` (feature `tui`, ratatui 0.29: 0.30 needs Rust 1.88)
    app.rs      the state and what each key does, testable without a terminal
    ui.rs       drawing (tests render it with TestBackend)
    mod.rs      the event loop; scan, plan and delete in background threads
  fsutil.rs     disk usage (allocated blocks, hard links once), human sizes, paths
  level.rs      Level: light < build < all
tests/
  projects_test.rs   detection, safety rule and the binary on temp git repos
  plugins_test.rs    user and project toolchain files, validation, new/add/remove/check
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

Toolchains are data: `toolchains/<name>.toml`, embedded by `build.rs` (the
format is in `README.md` and `devclean toolchains --help`).

1. The file: `name` (the file is named after it), `markers` (a file name,
   `*.ext`, or a path below the project such as
   `ProjectSettings/ProjectVersion.txt`), and `light`, `build`, `deps` with
   paths relative to the project (one `*` per segment). A path at a lower
   level inside one of a higher level is dropped automatically, and the scan
   skips the single-segment paths of the projects it finds.
2. A directory that holds other people's projects in any toolchain goes in
   `PRUNE_NAMES` (`scan.rs`).
3. A test in `tests/projects_test.rs` with a project of that toolchain,
   including something it must keep.
4. The table in `README.md` (the output of `devclean toolchains`).

Every toolchain file starts with `#:schema <SCHEMA_URL>`. A new field in
`Spec` (`toolchains.rs`) goes in `toolchain.schema.json` too;
`the_schema_matches_the_files` checks that they agree.

Rules from files are untrusted, built-in ones included: `Toolchain::validate`
refuses paths that leave the project, end in a bare `*`, or match `PROTECTED`
names (git files, `.env` files, lock files) or the toolchain's markers. Never
weaken it to make a rule pass; never add a rule for a name that can hold user
data or secrets (a virtualenv called `env` needs `requires = "pyvenv.cfg"`).
User files that fail are an error; `.devclean.toml` files that fail (they
come with other people's repositories) are skipped with a warning.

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
- Nothing outside `clean.rs` deletes; a front end (the CLI, a future TUI or
  GUI) plans with `projects`, `git` and `xcode`, then deletes through `clean`.
  Library types that a front end shows derive `Serialize`; paths serialize
  with `fsutil::ser_path`.
- Commit messages are short and lowercase, describing the change.
- Record user-visible changes in `CHANGELOG.md`.
