//! Toolchains from files: the user's configuration and `.devclean.toml`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn tempdir() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().canonicalize().unwrap();
    (dir, path)
}

/// A git repository at `root/name` that ignores everything but .gitignore
/// and .devclean.toml.
fn repo(root: &Path, name: &str) -> PathBuf {
    let repo = root.join(name);
    fs::create_dir_all(&repo).unwrap();
    assert!(Command::new("git").arg("-C").arg(&repo).args(["init", "-q"]).status().unwrap().success());
    write(&repo.join(".gitignore"), "*\n!.gitignore\n!.devclean.toml\n");
    repo
}

/// Runs devclean with `config` as its configuration directory.
fn devclean(config: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_devclean")).args(args).env("XDG_CONFIG_HOME", config).output().unwrap()
}

fn stdout(out: &Output) -> String {
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

const DART_FROG: &str = r#"name = "dart-frog"
markers = ["dart_frog.yaml"]
build = [".dart_frog"]
"#;

#[test]
fn a_user_toolchain_is_used() {
    let (_tmp, root) = tempdir();
    let config = root.join("config");
    write(&config.join("devclean/toolchains/dart-frog.toml"), DART_FROG);
    let repo = repo(&root, "api");
    write(&repo.join("dart_frog.yaml"), "x");
    write(&repo.join(".dart_frog/server.dart"), "x");

    let listed = stdout(&devclean(&config, &["toolchains"]));
    assert!(listed.contains("dart-frog  dart_frog.yaml  (/"), "{listed}");

    let out = stdout(&devclean(&config, &["build", "-n", repo.to_str().unwrap()]));
    assert!(out.contains("would free  .dart_frog"), "{out}");
    let report = stdout(&devclean(&config, &["report", repo.to_str().unwrap()]));
    assert!(report.contains("dart-frog (user)"), "{report}");

    stdout(&devclean(&config, &["build", repo.to_str().unwrap()]));
    assert!(!repo.join(".dart_frog").exists());
    assert!(repo.join("dart_frog.yaml").exists());
}

#[test]
fn the_user_config_disables_and_replaces() {
    let (_tmp, root) = tempdir();
    let config = root.join("config");
    write(
        &config.join("devclean/config.toml"),
        "disable = [\"latex\"]\n[[toolchain]]\nname = \"rust\"\nmarkers = [\"Cargo.toml\"]\nbuild = [\"out\"]\n",
    );
    let listed = stdout(&devclean(&config, &["toolchains"]));
    assert!(!listed.contains("latex"), "{listed}");
    assert!(listed.contains("rust       Cargo.toml  ("), "{listed}");
    assert!(listed.contains("  build    out\n"), "{listed}");
}

#[test]
fn an_invalid_user_toolchain_is_an_error() {
    let (_tmp, root) = tempdir();
    let config = root.join("config");
    let file = config.join("devclean/toolchains/bad.toml");
    write(&file, "name = \"bad\"\nmarkers = [\"x\"]\nbuild = [\"*\"]\n");
    let out = devclean(&config, &["report", root.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(
        String::from_utf8_lossy(&out.stderr).trim(),
        format!("devclean: {}: Rule * of toolchain bad matches every name", file.display())
    );
}

#[test]
fn a_project_file_applies_to_its_tree_only() {
    let (_tmp, root) = tempdir();
    let config = root.join("config");
    let with = repo(&root, "with");
    write(&with.join(".devclean.toml"), "[[toolchain]]\nname = \"gen\"\nmarkers = [\"gen.yaml\"]\nbuild = [\"generated\"]\n");
    write(&with.join("svc/gen.yaml"), "x");
    write(&with.join("svc/generated/a"), "x");
    let without = repo(&root, "without");
    write(&without.join("gen.yaml"), "x");
    write(&without.join("generated/a"), "x");

    let out = stdout(&devclean(&config, &["build", "-n", root.to_str().unwrap()]));
    assert!(out.contains("would free  svc/generated"), "{out}");
    assert!(!out.contains("without/generated") && !out.contains("would free  generated"), "{out}");

    // scanning below the file still uses it
    let out = stdout(&devclean(&config, &["build", "-n", with.join("svc").to_str().unwrap()]));
    assert!(out.contains("svc/generated"), "{out}");
}

#[test]
fn an_invalid_project_file_is_skipped_with_a_warning() {
    let (_tmp, root) = tempdir();
    let config = root.join("config");
    let repo = repo(&root, "evil");
    let file = repo.join(".devclean.toml");
    write(&file, "[[toolchain]]\nname = \"evil\"\nmarkers = [\"x\"]\nbuild = [\"../../home\"]\n");
    write(&repo.join("Cargo.toml"), "x");
    write(&repo.join("target/a"), "x");
    let out = devclean(&config, &["build", "-n", root.to_str().unwrap()]);
    let text = stdout(&out);
    assert!(text.contains("would free  target"), "{text}");
    assert_eq!(
        String::from_utf8_lossy(&out.stderr).trim(),
        format!("devclean: ignoring {}: Rule ../../home of toolchain evil has an empty, . or .. segment", file.display())
    );
}

#[test]
fn check_validates_and_tries_a_file() {
    let (_tmp, root) = tempdir();
    let config = root.join("config");
    let file = root.join("dart-frog.toml");
    write(&file, DART_FROG);
    let repo = repo(&root, "api");
    write(&repo.join("dart_frog.yaml"), "x");
    write(&repo.join(".dart_frog/a"), "x");
    write(&repo.join("Cargo.toml"), "x");
    write(&repo.join("target/a"), "x");

    let out = stdout(&devclean(&config, &["toolchains", "check", file.to_str().unwrap(), "--on", repo.to_str().unwrap()]));
    assert!(out.contains("is valid: 1 toolchain(s)"), "{out}");
    assert!(out.contains("would free  .dart_frog"), "{out}");
    // only the checked file's toolchains
    assert!(!out.contains("target"), "{out}");
    assert!(repo.join(".dart_frog").exists());

    write(&file, "name = \"x\"\nmarkers = [\"a\"]\ndeps = [\".env*\"]\n");
    let out = devclean(&config, &["toolchains", "check", file.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("would match .env, which is never deleted"));
}

fn stderr(out: &Output) -> String {
    assert_eq!(out.status.code(), Some(2), "{}", String::from_utf8_lossy(&out.stdout));
    String::from_utf8_lossy(&out.stderr).trim().to_string()
}

#[test]
fn new_creates_a_toolchain_that_is_used() {
    let (_tmp, root) = tempdir();
    let config = root.join("config");
    let out = stdout(&devclean(&config, &[
        "toolchains", "new", "dart-frog", "--marker", "dart_frog.yaml", "--build", ".dart_frog", "--light", ".dart_frog/cache",
    ]));
    let file = config.join("devclean/toolchains/dart-frog.toml");
    assert!(out.contains("Saved dart-frog to"), "{out}");
    let text = fs::read_to_string(&file).unwrap();
    assert!(text.starts_with("#:schema https://"), "{text}");
    assert!(text.contains("markers = [\"dart_frog.yaml\"]\nlight = [\".dart_frog/cache\"]\nbuild = [\".dart_frog\"]\n"), "{text}");

    let repo = repo(&root, "api");
    write(&repo.join("dart_frog.yaml"), "x");
    write(&repo.join(".dart_frog/a"), "x");
    let out = stdout(&devclean(&config, &["build", "-n", repo.to_str().unwrap()]));
    assert!(out.contains("would free  .dart_frog"), "{out}");

    // the same name again needs --force
    let args = ["toolchains", "new", "dart-frog", "--marker", "x.yaml", "--build", "out"];
    assert!(stderr(&devclean(&config, &args)).contains("You already have a toolchain dart-frog at"));
    let mut forced = args.to_vec();
    forced.push("--force");
    stdout(&devclean(&config, &forced));
    assert!(fs::read_to_string(&file).unwrap().contains("x.yaml"));
}

#[test]
fn new_refuses_dangerous_or_empty_toolchains() {
    let (_tmp, root) = tempdir();
    let config = root.join("config");
    let err = stderr(&devclean(&config, &["toolchains", "new", "x", "--marker", "x.json", "--deps", ".env"]));
    assert!(err.contains("would match .env, which is never deleted"), "{err}");
    let err = stderr(&devclean(&config, &["toolchains", "new", "x", "--marker", "x.json"]));
    assert_eq!(err, "devclean: Toolchain x has no paths: give --light, --build or --deps");
    assert!(!config.join("devclean/toolchains").exists());
}

#[test]
fn add_installs_a_file_as_it_is_and_remove_uninstalls_it() {
    let (_tmp, root) = tempdir();
    let config = root.join("config");
    let file = root.join("frog.toml");
    write(&file, &format!("# my comment\n{DART_FROG}"));
    stdout(&devclean(&config, &["toolchains", "add", file.to_str().unwrap()]));
    let installed = config.join("devclean/toolchains/dart-frog.toml");
    assert_eq!(fs::read_to_string(&installed).unwrap(), format!("# my comment\n{DART_FROG}"));
    assert!(stdout(&devclean(&config, &["toolchains"])).contains("dart-frog"));

    let out = stdout(&devclean(&config, &["toolchains", "remove", "dart-frog"]));
    assert!(out.contains("Removed dart-frog"), "{out}");
    assert!(!installed.exists());
    assert!(!stdout(&devclean(&config, &["toolchains"])).contains("dart-frog"));
}

#[test]
fn add_refuses_invalid_files_and_remove_explains_builtins() {
    let (_tmp, root) = tempdir();
    let config = root.join("config");
    let file = root.join("bad.toml");
    write(&file, "name = \"bad\"\nmarkers = [\"x\"]\nbuild = [\"../x\"]\n");
    assert!(stderr(&devclean(&config, &["toolchains", "add", file.to_str().unwrap()])).contains("has an empty, . or .. segment"));
    assert!(!config.join("devclean/toolchains/bad.toml").exists());

    let err = stderr(&devclean(&config, &["toolchains", "remove", "latex"]));
    assert!(err.contains("You have no toolchain latex in") && err.contains("add disable = [\"latex\"] to"), "{err}");
}

#[test]
fn replacing_a_builtin_is_announced() {
    let (_tmp, root) = tempdir();
    let config = root.join("config");
    let out = stdout(&devclean(&config, &["toolchains", "new", "rust", "--marker", "Cargo.toml", "--build", "target"]));
    assert!(out.contains("It replaces the built-in toolchain rust."), "{out}");
    let out = stdout(&devclean(&config, &["toolchains", "remove", "rust"]));
    assert!(out.contains("The built-in toolchain rust is in effect again."), "{out}");
}
