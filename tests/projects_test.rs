//! Detection, the safety rule and the commands, on throwaway repositories.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use devclean_rs::level::Level;
use devclean_rs::projects;
use devclean_rs::toolchains::Registry;
use devclean_rs::scan;

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn git(dir: &Path, args: &[&str]) {
    let ok = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=test", "-c", "user.email=test@example.com", "-c", "commit.gpgsign=false"])
        .args(args)
        .output()
        .unwrap()
        .status
        .success();
    assert!(ok, "git {args:?} failed");
}

/// A temporary directory with its real path (on macOS /var is /private/var).
fn tempdir() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().canonicalize().unwrap();
    (dir, path)
}

/// A git repository with a Rust crate and a Node app (ignored build output
/// and dependencies), plus a build/ that git does not ignore.
fn sample_repo(root: &Path) -> PathBuf {
    let repo = root.join("app");
    fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q"]);
    write(&repo.join(".gitignore"), "target/\nnode_modules/\n.next/\n");
    write(&repo.join("Cargo.toml"), "[package]\n");
    write(&repo.join("target/debug/incremental/a.bin"), "x");
    write(&repo.join("target/debug/app"), "x");
    write(&repo.join("web/package.json"), "{}");
    write(&repo.join("web/node_modules/lib/index.js"), "x");
    write(&repo.join("web/.next/cache/page"), "x");
    write(&repo.join("web/.next/server/page.js"), "x");
    write(&repo.join("web/build/out.js"), "x");
    repo
}

fn planned(root: &Path, level: Level) -> Vec<(String, String, bool)> {
    let scan = scan::scan_dir(root, &Registry::builtin());
    let mut out: Vec<(String, String, bool)> = projects::plan(&scan, level)
        .into_iter()
        .flat_map(|p| p.items)
        .map(|i| (i.category, i.path.strip_prefix(root).unwrap().display().to_string(), i.safe))
        .collect();
    out.sort_by(|a, b| a.1.cmp(&b.1));
    out
}

#[test]
fn light_keeps_build_output_and_dependencies() {
    let (_tmp, root) = tempdir();
    sample_repo(&root);
    assert_eq!(planned(&root, Level::Light), vec![
        ("rust".into(), "app/target/debug/incremental".into(), true),
        ("node".into(), "app/web/.next/cache".into(), true),
    ]);
}

#[test]
fn build_takes_whole_folders_and_respects_gitignore() {
    let (_tmp, root) = tempdir();
    sample_repo(&root);
    assert_eq!(planned(&root, Level::Build), vec![
        ("rust".into(), "app/target".into(), true),
        ("node".into(), "app/web/.next".into(), true),
        ("node".into(), "app/web/build".into(), false),
    ]);
}

#[test]
fn all_adds_dependencies() {
    let (_tmp, root) = tempdir();
    sample_repo(&root);
    let all = planned(&root, Level::All);
    assert!(all.contains(&("deps".into(), "app/web/node_modules".into(), true)));
}

#[test]
fn tracked_files_make_a_path_unsafe() {
    let (_tmp, root) = tempdir();
    let repo = sample_repo(&root);
    git(&repo, &["add", "-f", "target/debug/app"]);
    let build = planned(&root, Level::Build);
    assert!(build.contains(&("rust".into(), "app/target".into(), false)));
}

#[test]
fn projects_outside_git_are_never_safe() {
    let (_tmp, root) = tempdir();
    write(&root.join("loose/Cargo.toml"), "[package]\n");
    write(&root.join("loose/target/debug/x"), "x");
    assert_eq!(planned(&root, Level::Build), vec![("rust".into(), "loose/target".into(), false)]);
}

#[test]
fn latex_auxiliary_files_and_pycache() {
    let (_tmp, root) = tempdir();
    let repo = root.join("paper");
    fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q"]);
    write(&repo.join(".gitignore"), "*.aux\n*.log\n__pycache__/\n");
    write(&repo.join("main.tex"), "x");
    write(&repo.join("main.pdf"), "x");
    write(&repo.join("main.aux"), "x");
    write(&repo.join("main.log"), "x");
    write(&repo.join("tools/requirements.txt"), "x");
    write(&repo.join("tools/lib/__pycache__/m.pyc"), "x");
    assert_eq!(planned(&root, Level::Light), vec![
        ("latex".into(), "paper/main.aux".into(), true),
        ("latex".into(), "paper/main.log".into(), true),
        ("python".into(), "paper/tools/lib/__pycache__".into(), true),
    ]);
}

fn devclean(args: &[&str]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_devclean"))
        .args(args)
        // never the configuration of whoever runs the tests
        .env("XDG_CONFIG_HOME", "/nonexistent/devclean-test")
        .output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn dry_run_deletes_nothing() {
    let (_tmp, root) = tempdir();
    let repo = sample_repo(&root);
    let out = devclean(&["all", "-n", root.to_str().unwrap()]);
    assert!(out.contains("would free  target"), "{out}");
    assert!(repo.join("target").exists());
    assert!(repo.join("web/node_modules").exists());
}

#[test]
fn clean_deletes_only_what_is_safe() {
    let (_tmp, root) = tempdir();
    let repo = sample_repo(&root);
    write(&root.join("loose/Cargo.toml"), "[package]\n");
    write(&root.join("loose/target/x"), "x");
    let out = devclean(&["all", root.to_str().unwrap()]);
    assert!(out.contains("kept        web/build"), "{out}");
    assert!(!repo.join("target").exists());
    assert!(!repo.join("web/node_modules").exists());
    assert!(!repo.join("web/.next").exists());
    assert!(repo.join("web/build/out.js").exists());
    assert!(repo.join("Cargo.toml").exists());
    assert!(root.join("loose/target/x").exists());
}

#[test]
fn report_never_deletes() {
    let (_tmp, root) = tempdir();
    let repo = sample_repo(&root);
    let out = devclean(&["report", root.to_str().unwrap()]);
    assert!(out.contains("kept (not gitignored)"), "{out}");
    assert!(repo.join("target").exists());
}

#[test]
fn worktrees_are_removed_unless_dirty() {
    let (_tmp, root) = tempdir();
    let repo = root.join("repo");
    write(&repo.join("README"), "x");
    git(&repo, &["init", "-q"]);
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "init"]);
    let clean_wt = root.join("wt-clean");
    let dirty_wt = root.join("wt-dirty");
    git(&repo, &["worktree", "add", "-q", "-b", "a", clean_wt.to_str().unwrap()]);
    git(&repo, &["worktree", "add", "-q", "-b", "b", dirty_wt.to_str().unwrap()]);
    write(&dirty_wt.join("new"), "x");

    let out = devclean(&["worktrees", repo.to_str().unwrap()]);
    assert!(out.contains("dirty (use --force)"), "{out}");
    assert!(!clean_wt.exists());
    assert!(dirty_wt.exists());

    devclean(&["worktrees", "--force", repo.to_str().unwrap()]);
    assert!(!dirty_wt.exists());
}

#[test]
fn missing_path_is_an_error() {
    let out = Command::new(env!("CARGO_BIN_EXE_devclean")).args(["report", "/no/such/dir"]).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(String::from_utf8_lossy(&out.stderr).trim(), "devclean: /no/such/dir does not exist");
}

#[test]
fn deleting_checks_the_safety_rule_again() {
    use devclean_rs::clean::{self, Status};
    let (_tmp, root) = tempdir();
    let repo = sample_repo(&root);
    write(&root.join("loose/Cargo.toml"), "[package]\n");
    write(&root.join("loose/target/x"), "x");
    let plans = projects::plan(&scan::scan_dir(&root, &Registry::builtin()), Level::Build);
    let item = |path: &Path| plans.iter().flat_map(|p| &p.items).find(|i| i.path == path).unwrap().clone();

    // the plan went stale: target/ is no longer ignored
    let target = item(&repo.join("target"));
    assert!(target.safe);
    write(&repo.join(".gitignore"), "node_modules/\n.next/\n");
    let outcome = clean::project_item(&target, false);
    assert_eq!(outcome.status, Status::Kept);
    assert!(repo.join("target/debug/app").exists());

    // a front end that marks paths safe cannot delete them
    let mut build = item(&repo.join("web/build"));
    build.safe = true;
    assert_eq!(clean::project_item(&build, false).status, Status::Kept);
    assert!(repo.join("web/build/out.js").exists());
    let mut loose = item(&root.join("loose/target"));
    loose.safe = true;
    assert_eq!(clean::project_item(&loose, false).status, Status::Skipped);
    assert!(root.join("loose/target/x").exists());

    let next = item(&repo.join("web/.next"));
    assert_eq!(clean::project_item(&next, true).status, Status::WouldFree);
    assert!(repo.join("web/.next").exists());
    assert_eq!(clean::project_item(&next, false).status, Status::Freed);
    assert!(!repo.join("web/.next").exists());
}

fn json(args: &[&str]) -> serde_json::Value {
    serde_json::from_str(&devclean(args)).unwrap()
}

/// (path relative to `root`, status) of each item of a JSON result.
fn statuses(items: &serde_json::Value, root: &Path) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = items
        .as_array()
        .unwrap()
        .iter()
        .map(|i| {
            let path = Path::new(i["path"].as_str().unwrap()).strip_prefix(root).unwrap().display().to_string();
            (path, i["status"].as_str().unwrap().to_string())
        })
        .collect();
    out.sort();
    out
}

#[test]
fn json_output_of_report_and_clean() {
    let (_tmp, root) = tempdir();
    let repo = sample_repo(&root);
    write(&root.join("loose/Cargo.toml"), "[package]\n");
    write(&root.join("loose/target/x"), "x");
    let r = root.to_str().unwrap();

    let report = json(&["report", "--json", r]);
    assert_eq!(report["level"], "all");
    let repos = report["repos"].as_array().unwrap();
    assert_eq!(repos.len(), 2);
    assert_eq!(repos[0]["repo"], repo.to_str().unwrap());
    assert!(repos[0]["kept"].as_u64().unwrap() > 0);
    assert!(repos[1]["repo"].is_null());
    let item = &repos[0]["items"][0];
    assert!(item["category"].is_string() && item["size"].is_u64() && item["safe"].is_boolean());

    let dry = json(&["all", "-n", "--json", r]);
    assert_eq!(dry["dry_run"], true);
    assert_eq!(
        statuses(&dry["items"], &root),
        vec![
            ("app/target".into(), "would_free".into()),
            ("app/web/.next".into(), "would_free".into()),
            ("app/web/build".into(), "kept".into()),
            ("app/web/node_modules".into(), "would_free".into()),
            ("loose/target".into(), "skipped".into()),
        ]
    );
    assert!(repo.join("target").exists());

    let done = json(&["all", "--json", r]);
    assert_eq!(done["freed"], dry["freed"]);
    assert!(statuses(&done["items"], &root).contains(&("app/target".into(), "freed".into())));
    assert!(!repo.join("target").exists());
    assert!(repo.join("web/build/out.js").exists());
    assert!(root.join("loose/target/x").exists());
}

#[test]
fn json_output_of_worktrees_and_toolchains() {
    let (_tmp, root) = tempdir();
    let repo = root.join("repo");
    write(&repo.join("README"), "x");
    git(&repo, &["init", "-q"]);
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "init"]);
    let dirty_wt = root.join("wt-dirty");
    git(&repo, &["worktree", "add", "-q", "-b", "b", dirty_wt.to_str().unwrap()]);
    write(&dirty_wt.join("new"), "x");

    let out = json(&["worktrees", "--json", repo.to_str().unwrap()]);
    assert_eq!(statuses(&out["worktrees"], &root), vec![("wt-dirty".into(), "skipped".into())]);
    assert_eq!(out["worktrees"][0]["reason"], "dirty");
    assert!(dirty_wt.exists());

    let list = json(&["toolchains", "--json"]);
    let rust = list.as_array().unwrap().iter().find(|t| t["name"] == "rust").unwrap();
    assert_eq!(rust["origin"], "built in");
    assert!(rust["rules"].as_array().unwrap().iter().any(|r| r["path"] == "target" && r["level"] == "build"));
}

#[test]
fn interactive_needs_a_terminal_and_its_flags_need_it() {
    let (_tmp, root) = tempdir();
    let repo = sample_repo(&root);
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_devclean"))
            .args(args)
            .env("XDG_CONFIG_HOME", "/nonexistent/devclean-test")
            .output()
            .unwrap()
    };
    let out = run(&["-i", root.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(2));
    if cfg!(feature = "tui") {
        assert_eq!(
            String::from_utf8_lossy(&out.stderr).trim(),
            "devclean: The interactive interface needs a terminal; use report or a level instead"
        );
    }
    assert!(repo.join("target").exists());
    // paths and -n at the top only go with -i
    assert!(!run(&[root.to_str().unwrap()]).status.success());
    assert!(!run(&["-n"]).status.success());
    assert!(run(&["report", root.to_str().unwrap()]).status.success());
}

/// A git repository at `root/name` that ignores the given patterns.
fn repo_ignoring(root: &Path, name: &str, ignore: &str) -> PathBuf {
    let repo = root.join(name);
    fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q"]);
    write(&repo.join(".gitignore"), ignore);
    repo
}

fn categories_of(root: &Path, level: Level) -> Vec<(String, String)> {
    planned(root, level).into_iter().map(|(c, p, _)| (c, p)).collect()
}

#[test]
fn java_and_kotlin() {
    let (_tmp, root) = tempdir();
    let repo = repo_ignoring(&root, "jvm", "target/\nbuild/\n.gradle/\n");
    write(&repo.join("api/pom.xml"), "x");
    write(&repo.join("api/target/classes/A.class"), "x");
    write(&repo.join("android/settings.gradle.kts"), "x");
    write(&repo.join("android/.gradle/8.0/x"), "x");
    write(&repo.join("android/app/build.gradle.kts"), "x");
    write(&repo.join("android/app/build/tmp/x"), "x");
    write(&repo.join("android/app/build/outputs/app.apk"), "x");
    assert_eq!(categories_of(&root, Level::Light), vec![("gradle".into(), "jvm/android/app/build/tmp".into())]);
    assert_eq!(categories_of(&root, Level::Build), vec![
        ("gradle".into(), "jvm/android/.gradle".into()),
        ("gradle".into(), "jvm/android/app/build".into()),
        ("maven".into(), "jvm/api/target".into()),
    ]);
}

#[test]
fn python_variants() {
    let (_tmp, root) = tempdir();
    let repo = repo_ignoring(&root, "py", "*.egg-info/\n.tox/\nenv/\nnotenv/\n.ipynb_checkpoints/\n.env\n");
    write(&repo.join("Pipfile"), "x");
    write(&repo.join("pkg.egg-info/PKG-INFO"), "x");
    write(&repo.join(".tox/py312/x"), "x");
    write(&repo.join("env/pyvenv.cfg"), "x");
    write(&repo.join("notenv/x"), "x");
    write(&repo.join(".env"), "SECRET=1");
    write(&repo.join("notebooks/.ipynb_checkpoints/a.ipynb"), "x");
    assert_eq!(categories_of(&root, Level::All), vec![
        ("python".into(), "py/.tox".into()),
        ("deps".into(), "py/env".into()),
        ("python".into(), "py/notebooks/.ipynb_checkpoints".into()),
        ("python".into(), "py/pkg.egg-info".into()),
    ]);
    assert!(repo.join(".env").exists());
}

#[test]
fn csharp_cmake_swift_elixir_and_more() {
    let (_tmp, root) = tempdir();
    let repo = repo_ignoring(&root, "mix", "*\n!.gitignore\n");
    write(&repo.join("cs/App.csproj"), "x");
    write(&repo.join("cs/TestResults/r.trx"), "x");
    write(&repo.join("cs/bin/Debug/App.dll"), "x");
    write(&repo.join("cpp/CMakeLists.txt"), "x");
    write(&repo.join("cpp/cmake-build-debug/a.o"), "x");
    write(&repo.join("swift/Package.swift"), "x");
    write(&repo.join("swift/.build/debug/x"), "x");
    write(&repo.join("ex/mix.exs"), "x");
    write(&repo.join("ex/_build/dev/x"), "x");
    write(&repo.join("ex/deps/jason/mix.exs"), "x");
    write(&repo.join("ex/deps/jason/_build/x"), "x");
    write(&repo.join("zig/build.zig"), "x");
    write(&repo.join("zig/zig-out/bin/x"), "x");
    write(&repo.join("hs/stack.yaml"), "x");
    write(&repo.join("hs/.stack-work/x"), "x");
    write(&repo.join("game/project.godot"), "x");
    write(&repo.join("game/.godot/x"), "x");
    write(&repo.join("web/composer.json"), "x");
    write(&repo.join("web/vendor/acme/lib/composer.json"), "x");
    write(&repo.join("rails/Gemfile"), "x");
    write(&repo.join("rails/tmp/cache/x"), "x");
    write(&repo.join("rails/vendor/bundle/x"), "x");
    assert_eq!(categories_of(&root, Level::All), vec![
        ("cmake".into(), "mix/cpp/cmake-build-debug".into()),
        ("dotnet".into(), "mix/cs/TestResults".into()),
        ("dotnet".into(), "mix/cs/bin".into()),
        ("elixir".into(), "mix/ex/_build".into()),
        // deps/jason is not scanned as a project of its own
        ("deps".into(), "mix/ex/deps".into()),
        ("godot".into(), "mix/game/.godot".into()),
        ("haskell".into(), "mix/hs/.stack-work".into()),
        ("ruby".into(), "mix/rails/tmp/cache".into()),
        ("deps".into(), "mix/rails/vendor/bundle".into()),
        ("swift".into(), "mix/swift/.build".into()),
        ("deps".into(), "mix/web/vendor".into()),
        ("zig".into(), "mix/zig/zig-out".into()),
    ]);
}

#[test]
fn unity_is_found_by_its_project_settings() {
    let (_tmp, root) = tempdir();
    let repo = repo_ignoring(&root, "unity", "Library/\nTemp/\nLogs/\n");
    write(&repo.join("Game/ProjectSettings/ProjectVersion.txt"), "x");
    write(&repo.join("Game/Library/PackageCache/com.unity.x/package.json"), "x");
    write(&repo.join("Game/Library/PackageCache/com.unity.x/.next/cache/x"), "x");
    write(&repo.join("Game/Temp/x"), "x");
    write(&repo.join("Game/Library/x"), "x");
    assert_eq!(categories_of(&root, Level::Light), vec![("unity".into(), "unity/Game/Temp".into())]);
    assert_eq!(categories_of(&root, Level::Build), vec![
        ("unity".into(), "unity/Game/Library".into()),
        ("unity".into(), "unity/Game/Temp".into()),
    ]);
}

#[test]
fn toolchains_command_lists_the_table() {
    let out = devclean(&["toolchains"]);
    assert!(out.contains("maven      pom.xml"), "{out}");
    assert!(out.contains("unity      ProjectSettings/ProjectVersion.txt"), "{out}");
}
