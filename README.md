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
```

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

Supported toolchains (`devclean toolchains` prints this table):

```
flutter    pubspec.yaml
  light    build/app/outputs  build/test_cache
  build    build  .dart_tool
  all      ios/Pods  ios/.symlinks  macos/Pods  android/.gradle  android/.cxx  android/app/build  .flutter-plugins-dependencies
node       package.json
  light    .next/cache  .next/dev  .turbo/cache  .parcel-cache  .angular/cache  .eslintcache  node_modules/.cache  node_modules/.vite
  build    .next  .nuxt  .output  .svelte-kit  .astro  .docusaurus  .turbo  dist  build  out  coverage  storybook-static  *.tsbuildinfo
  all      node_modules  .yarn/cache  .pnpm-store
rust       Cargo.toml
  light    target/*/incremental  target/*/*/incremental
  build    target
dotnet     *.csproj, *.fsproj, *.vbproj
  light    TestResults
  build    bin  obj
python     pyproject.toml, requirements.txt, setup.py, setup.cfg, Pipfile, tox.ini
  light    .pytest_cache  .mypy_cache  .ruff_cache  .pytype  .pyre  .hypothesis  htmlcov  .coverage
  build    build  dist  .eggs  *.egg-info  .tox  .nox
  all      .venv  venv  env
maven      pom.xml
  build    target
gradle     build.gradle, build.gradle.kts, settings.gradle, settings.gradle.kts
  light    build/tmp  build/reports  build/test-results
  build    build  .gradle  .kotlin  .cxx
scala      build.sbt
  build    target  project/target  project/project  .bloop  .metals
cmake      CMakeLists.txt
  build    build  cmake-build-*  out
swift      Package.swift
  build    .build
cocoapods  Podfile
  all      Pods
elixir     mix.exs
  light    .elixir_ls
  build    _build
  all      deps
haskell    stack.yaml, cabal.project, *.cabal
  build    .stack-work  dist-newstyle
zig        build.zig
  build    zig-cache  .zig-cache  zig-out
php        composer.json
  all      vendor
ruby       Gemfile
  light    tmp/cache
  all      vendor/bundle
unity      ProjectSettings/ProjectVersion.txt
  light    Logs  Temp
  build    Library  obj
godot      project.godot
  build    .godot  .import
latex      *.tex
  light    *.aux  *.log  *.bcf  *.blg  *.fls  *.fdb_latexmk  *.out  *.run.xml  *.synctex.gz  *.toc  *.lof  *.lot  *.nav  *.snm  *.xdv  *.bbl  *-blx.bib  _minted*

Anywhere in a tree, at level light: __pycache__ (python), .ipynb_checkpoints (python).
```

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
