# devclean-rs

`devclean` reclaims disk space from developer projects and Xcode, deleting
only what the toolchains regenerate. It runs on macOS and Linux.

```sh
devclean                      # report for the current directory; never deletes
devclean report ~/Projects    # what can be reclaimed, by repository and category
devclean build -n ~/Projects  # dry run: what `build` would delete
devclean build ~/Projects     # delete it
devclean worktrees ~/Projects # remove extra git worktrees (branches are kept)
devclean xcode                # Xcode report (macOS)
devclean xcode build -n       # dry run of the Xcode cleanup
devclean -i ~/Projects        # choose what to delete, interactively
```

`devclean -i [paths]` opens an interactive interface in the terminal: the
repositories with what each one can reclaim, folded; select or deselect
paths one by one or by repository (`space`, `a` all, `n` none, `←→` fold),
change the level with `1` `2` `3` (it starts at `--level`, `build` by
default), and delete the selection with `d` after confirming. Only paths
that pass the safety rule can be selected, and it is checked again right
before deleting. `-n` makes it a dry run. It is the `tui` feature, on by
default (`cargo build --no-default-features` leaves it out).

Every command except `toolchains new|add|remove|check` takes `--json` to
print its result as JSON instead of text (for scripts and other front ends):
`report` gives each repository with its items (`category`, `path`, `size`,
`safe`); the levels, `worktrees` and `xcode <level>` give each path with its
`status` (`freed`, `would_free`, `kept`, `skipped`, `stale` or `failed`) and
a `reason` when it was not deleted.

## Safety

- A project path is deleted only if **git ignores it and tracks nothing
  inside it**. Projects outside a git repository are reported but never
  touched.
- `report` (the default) and `-n` never delete anything.
- Lock files are never removed. Worktrees with uncommitted changes are kept
  unless `--force`.

## Projects

Projects are found anywhere under the given paths by their marker files, also
when nested (a Flutter app inside a Rust repository, a submodule, Gradle
modules). Each level includes the previous one:

| Level | Deletes | Afterwards |
|---|---|---|
| `light` | caches; keeps incremental build state | the next build stays fast |
| `build` | build output (`target`, `build`, `.next`, `bin`, `obj`, `.build`, `_build`...) | full rebuilds |
| `all` | dependencies (`node_modules`, `Pods`, `.venv`, `vendor`, `deps`...) | reinstall dependencies |

Built-in toolchains (`devclean toolchains` prints this table, with yours):

```
cmake      CMakeLists.txt
  build    build  cmake-build-*  out
cocoapods  Podfile
  all      Pods
dotnet     *.csproj, *.fsproj, *.vbproj
  light    TestResults
  build    bin  obj
elixir     mix.exs
  light    .elixir_ls
  build    _build
  all      deps
flutter    pubspec.yaml
  light    build/app/outputs  build/test_cache
  build    build  .dart_tool
  all      ios/Pods  ios/.symlinks  macos/Pods  android/.gradle  android/.cxx  android/app/build  .flutter-plugins-dependencies
godot      project.godot
  build    .godot  .import
gradle     build.gradle, build.gradle.kts, settings.gradle, settings.gradle.kts
  light    build/tmp  build/reports  build/test-results
  build    build  .gradle  .kotlin  .cxx
haskell    stack.yaml, cabal.project, *.cabal
  build    .stack-work  dist-newstyle
latex      *.tex
  light    *.aux  *.log  *.bcf  *.blg  *.fls  *.fdb_latexmk  *.out  *.run.xml  *.synctex.gz  *.toc  *.lof  *.lot  *.nav  *.snm  *.xdv  *.bbl  *-blx.bib  _minted*
maven      pom.xml
  build    target
node       package.json
  light    .next/cache  .next/dev  .turbo/cache  .parcel-cache  .angular/cache  .eslintcache  node_modules/.cache  node_modules/.vite
  build    .next  .nuxt  .output  .svelte-kit  .astro  .docusaurus  .turbo  dist  build  out  coverage  storybook-static  *.tsbuildinfo
  all      node_modules  .yarn/cache  .pnpm-store
php        composer.json
  all      vendor
python     pyproject.toml, requirements.txt, setup.py, setup.cfg, Pipfile, tox.ini
  light    .pytest_cache  .mypy_cache  .ruff_cache  .pytype  .pyre  .hypothesis  htmlcov  .coverage
  build    build  dist  .eggs  *.egg-info  .tox  .nox
  all      .venv  venv  env (with pyvenv.cfg)
  anywhere __pycache__  .ipynb_checkpoints (light, anywhere in the tree)
ruby       Gemfile
  light    tmp/cache
  all      vendor/bundle
rust       Cargo.toml
  light    target/*/incremental  target/*/*/incremental
  build    target
scala      build.sbt
  build    target  project/target  project/project  .bloop  .metals
swift      Package.swift
  build    .build
unity      ProjectSettings/ProjectVersion.txt
  light    Logs  Temp
  build    Library  obj
zig        build.zig
  build    zig-cache  .zig-cache  zig-out
```

## Your own toolchains

Toolchains are TOML files, so a new language needs no Rust. Besides the
built-in ones, devclean reads:

| File | Scope |
|---|---|
| `~/.config/devclean/toolchains/*.toml` | one toolchain per file, for every scan |
| `~/.config/devclean/config.toml` | `disable = ["latex"]` and `[[toolchain]]` tables |
| `.devclean.toml` in any directory | `disable` and `[[toolchain]]`, for that tree only (also when scanning below it) |

`$XDG_CONFIG_HOME` replaces `~/.config`. A toolchain with the name of another
replaces it.

```toml
# ~/.config/devclean/toolchains/dart-frog.toml
name = "dart-frog"
markers = ["dart_frog.yaml"]        # file names, "*.ext", or "sub/file"
light = [".dart_frog/cache"]        # caches
build = [".dart_frog", "*.o"]       # build output
deps = [{ path = "env", requires = "pyvenv.cfg" }]   # dependencies (level all)
anywhere = ["__pycache__"]          # cache folders found anywhere in the tree
```

Paths are relative to the project; a segment may hold one `*`. Rules from
files are refused if they leave the project (`..`, `/`, `~`), end in a bare
`*`, or could match git files, `.env` files, lock files or the toolchain's
own markers. And every path still has to pass the git rule.

The `toolchains` command manages yours, so you need not edit files by hand:

```sh
devclean toolchains new dart-frog --marker dart_frog.yaml --build .dart_frog --light .dart_frog/cache
devclean toolchains add frog.toml                      # validate a file and install it
devclean toolchains remove dart-frog
devclean toolchains check frog.toml --on ~/Projects/api   # validate, then a dry run with only its rules
devclean toolchains                                    # list what is in effect
```

`new` and `add` refuse an existing toolchain of yours unless `--force`, and
say when yours replaces a built-in one; `remove` brings the built-in back. To
turn off a built-in toolchain, add `disable = ["latex"]` to
`~/.config/devclean/config.toml`.

Reports name the origin of rules that are not built in: `dart-frog (user)`,
`gen (project)`. An invalid user file stops devclean; an invalid
`.devclean.toml` (someone else's repository) is skipped with a warning.

### Editor support

`toolchain.schema.json` is a JSON Schema of toolchain files. With
[Even Better TOML](https://marketplace.visualstudio.com/items?itemName=tamasfe.even-better-toml)
in VS Code, a file whose first line is

```toml
#:schema https://raw.githubusercontent.com/raudel25/devclean-rs/main/toolchain.schema.json
```

gets completion, descriptions on hover and errors as you type. Files made
with `devclean toolchains new` already have it. The schema checks the shape of
the file; `devclean toolchains check` also checks protected files and markers.

## Contributing a toolchain

Add `toolchains/<name>.toml` (it is embedded in the binary by `build.rs`), a
test in `tests/projects_test.rs` with a sample project, including something
the rules must keep, and run `cargo test`, which validates every built-in
file.

## Xcode (macOS)

| Level | Deletes |
|---|---|
| `light` | DerivedData of projects that no longer exist, simulator caches and logs, SwiftUI previews, device logs |
| `build` | + all DerivedData, documentation cache, device support of older OS versions (the newest of each platform is kept), simulators whose runtime is no longer installed |
| `--archives` | archives older than `--older-than` days (365 by default); the newest archive of each app is always kept, since archives hold the dSYMs of released builds |

## Install

Download the binary for your platform from the
[releases](https://github.com/raudel25/devclean-rs/releases), or build it:

```sh
cargo install --path .
```

It needs `git` (and `xcrun` for simulators).

## Similar tools

[kondo](https://github.com/tbillington/kondo) and
[npkill](https://github.com/voidcosmos/npkill) clean project folders without
the git rule or levels; [DevCleaner for Xcode](https://github.com/vashpan/xcode-dev-cleaner)
is a macOS app for Xcode data only.
