//! The commands: what they print, as text or JSON. Deleting goes through
//! `clean`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rayon::prelude::*;
use serde_json::{Value, json};

use crate::clean::{self, Outcome, Status};
use crate::fsutil::{display, human};
use crate::git;
use crate::level::Level;
use crate::projects::{self, RepoPlan};
use crate::scan;
use crate::toolchains::{self, Registry, Source, ToolchainSpec};
use crate::xcode;

/// The base that paths are shown relative to: the root when there is one.
fn base(roots: &[PathBuf]) -> Option<&Path> {
    match roots {
        [root] => Some(root.as_path()),
        _ => None,
    }
}

fn roots_label(roots: &[PathBuf]) -> String {
    roots.iter().map(|r| display(r, None)).collect::<Vec<_>>().join(", ")
}

fn lossy(paths: &[PathBuf]) -> Vec<String> {
    paths.iter().map(|p| p.to_string_lossy().into_owned()).collect()
}

/// The name of a repository: relative to the root, or the root's own name.
fn repo_label(repo: &Path, base: Option<&Path>) -> String {
    if base == Some(repo) {
        return repo.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| display(repo, None));
    }
    display(repo, base)
}

fn print_json(value: &Value) {
    println!("{}", serde_json::to_string_pretty(value).expect("JSON values always serialize"));
}

/// An outcome with the fields of its context (repository, category).
fn with(outcome: &Outcome, extra: Value) -> Value {
    let mut value = serde_json::to_value(outcome).expect("outcomes always serialize");
    if let (Value::Object(map), Value::Object(extra)) = (&mut value, extra) {
        map.extend(extra);
    }
    value
}

/// The word of an outcome in text output.
fn verb(status: Status) -> &'static str {
    match status {
        Status::Freed => "freed",
        Status::WouldFree => "would free",
        Status::Kept => "kept",
        Status::Skipped => "skipped",
        Status::Stale => "stale",
        Status::Failed => "failed",
    }
}

pub fn report(roots: &[PathBuf], registry: &Registry, json: bool) {
    let base = base(roots);
    if !json {
        println!("Scanning {} — reclaimable at level 'all', by category:", roots_label(roots));
        println!();
    }

    let scan = scan::scan_all(roots, registry);
    warn(&scan);
    let plans = projects::plan(&scan, Level::All);
    let worktrees: BTreeMap<PathBuf, usize> = scan
        .main_repos(roots)
        .into_par_iter()
        .map(|r| {
            let n = git::worktrees(&r).len();
            (r, n)
        })
        .filter(|(_, n)| *n > 0)
        .collect();
    let with_items: Vec<&PathBuf> = plans.iter().filter_map(|p| p.repo.as_ref()).collect();
    let only_worktrees: Vec<(&PathBuf, &usize)> = worktrees.iter().filter(|(r, _)| !with_items.contains(r)).collect();
    let total: u64 = plans.iter().filter(|p| p.repo.is_some()).map(RepoPlan::reclaimable).sum();
    let shown = with_items.len() + only_worktrees.len();

    if json {
        let mut repos: Vec<Value> = plans
            .iter()
            .map(|plan| {
                let n = plan.repo.as_ref().and_then(|r| worktrees.get(r)).copied().unwrap_or(0);
                json!({
                    "repo": plan.repo.as_ref().map(|r| r.to_string_lossy()),
                    "reclaimable": if plan.repo.is_some() { plan.reclaimable() } else { 0 },
                    "kept": plan.kept(),
                    "worktrees": n,
                    "items": plan.items,
                })
            })
            .collect();
        repos.extend(only_worktrees.iter().map(|(repo, n)| {
            json!({ "repo": repo.to_string_lossy(), "reclaimable": 0, "kept": 0, "worktrees": n, "items": [] })
        }));
        print_json(&json!({
            "roots": lossy(roots),
            "level": Level::All,
            "repos": repos,
            "reclaimable": total,
            "repositories": shown,
            "scanned": scan.repos.len(),
            "warnings": scan.warnings,
        }));
        return;
    }

    for plan in &plans {
        match &plan.repo {
            Some(repo) => {
                println!("{:<48} {:>8}", repo_label(repo, base), human(plan.reclaimable()));
                print_categories(plan, true);
                if plan.kept() > 0 {
                    println!("  {:<24} {:>8}", "kept (not gitignored)", human(plan.kept()));
                }
                if let Some(n) = worktrees.get(repo) {
                    println!("  {:<24} {:>8}", "extra worktrees", n);
                }
            }
            None => {
                println!("{:<48} {:>8}", "outside git (never cleaned)", human(plan.total()));
                print_categories(plan, false);
            }
        }
        println!();
    }
    for (repo, n) in &only_worktrees {
        println!("{:<48} {:>8}", repo_label(repo, base), "-");
        println!("  {:<24} {:>8}", "extra worktrees", n);
        println!();
    }
    if shown == 0 && plans.is_empty() {
        println!("Nothing to clean.");
        return;
    }
    println!("{} reclaimable in {} repositories ({} scanned).", human(total), shown, scan.repos.len());
    println!("Run 'devclean light|build|all' to reclaim, or add -n for a dry run.");
}

fn print_categories(plan: &RepoPlan, only_safe: bool) {
    let mut sizes: BTreeMap<&str, u64> = BTreeMap::new();
    for item in plan.items.iter().filter(|i| i.safe || !only_safe) {
        *sizes.entry(item.category.as_str()).or_default() += item.size;
    }
    for (category, size) in sizes {
        println!("  {category:<24} {:>8}", human(size));
    }
}

pub fn clean(roots: &[PathBuf], level: Level, dry: bool, registry: &Registry, json: bool) {
    let base = base(roots);
    if !json {
        if dry {
            println!("DRY RUN — nothing will be deleted.");
        }
        println!("Cleaning {} at level '{}'.", roots_label(roots), level.name());
        println!();
    }

    let scan = scan::scan_all(roots, registry);
    warn(&scan);
    let plans = projects::plan(&scan, level);
    let mut freed = 0;
    let mut results = Vec::new();
    for plan in &plans {
        if !json {
            match &plan.repo {
                Some(repo) => println!("{}", repo_label(repo, base)),
                None => println!("outside git — skipped ({} paths, {})", plan.items.len(), human(plan.total())),
            }
        }
        for item in &plan.items {
            let outcome = clean::project_item(item, dry);
            freed += outcome.freed();
            if json {
                results.push(with(&outcome, json!({
                    "repo": plan.repo.as_ref().map(|r| r.to_string_lossy()),
                    "category": item.category,
                })));
                continue;
            }
            let rel = display(&item.path, plan.repo.as_deref().or(base));
            let detail = match (outcome.status, &outcome.reason) {
                (Status::Kept | Status::Failed, Some(reason)) => reason.clone(),
                _ => format!("{:>8}", human(outcome.size)),
            };
            println!("    {:<11} {rel:<55} {detail}", verb(outcome.status));
        }
        if !json {
            println!();
        }
    }

    if json {
        print_json(&json!({
            "roots": lossy(roots),
            "level": level,
            "dry_run": dry,
            "items": results,
            "freed": freed,
            "warnings": scan.warnings,
        }));
        return;
    }
    if dry {
        println!("Would free {}.", human(freed));
        return;
    }
    println!("Freed {}.", human(freed));
    match level {
        Level::Light => {}
        Level::Build => println!("Next: 'flutter pub get' in Flutter apps before building; cargo/dotnet rebuild on demand."),
        Level::All => println!("Next: 'yarn'/'npm install', 'flutter pub get', 'pip install -r requirements.txt' as needed."),
    }
}

pub fn worktrees(roots: &[PathBuf], dry: bool, force: bool, registry: &Registry, json: bool) {
    let base = base(roots);
    if !json {
        if dry {
            println!("DRY RUN — nothing will be deleted.");
        }
        println!("Removing extra git worktrees under {}.", roots_label(roots));
        println!();
    }

    let scan = scan::scan_all(roots, registry);
    warn(&scan);
    let mut freed = 0;
    let mut found = false;
    let mut results = Vec::new();
    for repo in scan.main_repos(roots) {
        let outcomes = clean::worktrees(&repo, dry, force);
        if outcomes.is_empty() {
            continue;
        }
        found = true;
        if !json {
            println!("{}", repo_label(&repo, base));
        }
        for outcome in &outcomes {
            freed += outcome.freed();
            if json {
                results.push(with(outcome, json!({ "repo": repo.to_string_lossy() })));
                continue;
            }
            let shown = display(&outcome.path, None);
            let line = match outcome.status {
                Status::Stale => shown,
                Status::Skipped => format!("{shown:<55} dirty (use --force)"),
                Status::Failed => format!("{shown:<55} {}", outcome.reason.as_deref().unwrap_or_default()),
                _ => format!("{shown:<55} {:>8}", human(outcome.size)),
            };
            println!("    {:<11} {line}", verb(outcome.status));
        }
        if !json {
            println!();
        }
    }
    if json {
        print_json(&json!({
            "roots": lossy(roots),
            "dry_run": dry,
            "force": force,
            "worktrees": results,
            "freed": freed,
            "warnings": scan.warnings,
        }));
        return;
    }
    if !found {
        println!("No extra worktrees.");
        return;
    }
    println!("{} {}. Branches are kept.", if dry { "Would free" } else { "Freed" }, human(freed));
}

pub struct XcodeOptions {
    /// None for the report.
    pub level: Option<Level>,
    pub dry: bool,
    pub archives: bool,
    pub older_than_days: u64,
    pub json: bool,
}

pub fn xcode(library: &Path, options: &XcodeOptions) {
    let age = Duration::from_secs(options.older_than_days * 24 * 60 * 60);
    let items = xcode::plan(library, age, true);
    let Some(level) = options.level else {
        xcode_report(library, &items, options.older_than_days, options.json);
        return;
    };

    let running = !options.dry && xcode::xcode_running();
    if !options.json {
        if options.dry {
            println!("DRY RUN — nothing will be deleted.");
        } else if running {
            println!("Warning: Xcode is running; it may recreate or hold some of these files.");
        }
        println!(
            "Cleaning Xcode data at level '{}'{}.",
            level.name(),
            if options.archives { format!(", with archives older than {} days", options.older_than_days) } else { String::new() }
        );
        println!();
    }

    let selected: Vec<&xcode::XItem> = items.iter().filter(|i| i.selected(level, options.archives)).collect();
    let mut freed = 0;
    let mut results = Vec::new();
    for item in &selected {
        let outcome = clean::xcode_item(item, options.dry);
        freed += outcome.freed();
        if options.json {
            results.push(with(&outcome, json!({ "category": item.category })));
            continue;
        }
        let label = format!("{:<24} {}", item.category, display(&item.path, Some(library)));
        let detail = match &outcome.reason {
            Some(reason) => reason.clone(),
            None => format!("{:>8}", human(outcome.size)),
        };
        println!("    {:<11} {label:<79} {detail}", verb(outcome.status));
    }
    if options.json {
        print_json(&json!({
            "library": library.to_string_lossy(),
            "level": level,
            "dry_run": options.dry,
            "archives": options.archives,
            "older_than_days": options.older_than_days,
            "xcode_running": running,
            "items": results,
            "freed": freed,
        }));
        return;
    }
    if selected.is_empty() {
        println!("Nothing to clean.");
        return;
    }
    println!();
    println!("{} {}.", if options.dry { "Would free" } else { "Freed" }, human(freed));
}

fn xcode_report(library: &Path, items: &[xcode::XItem], older_than_days: u64, json: bool) {
    if json {
        let total = |level| -> u64 { items.iter().filter(|i| i.selected(level, false)).map(|i| i.size).sum() };
        let archives: u64 = items.iter().filter(|i| i.level.is_none()).map(|i| i.size).sum();
        print_json(&json!({
            "library": library.to_string_lossy(),
            "older_than_days": older_than_days,
            "items": items,
            "light": total(Level::Light),
            "build": total(Level::Build),
            "archives": archives,
        }));
        return;
    }
    println!("Xcode data in {} — reclaimable by category:", display(&library.join("Developer"), None));
    println!();
    if items.is_empty() {
        println!("Nothing to clean.");
        return;
    }
    // category -> (level, size, count), in the order they were found
    let mut rows: Vec<(&str, Option<Level>, u64, usize)> = Vec::new();
    for item in items {
        match rows.iter_mut().find(|r| r.0 == item.category) {
            Some(row) => {
                row.2 += item.size;
                row.3 += 1;
            }
            None => rows.push((item.category, item.level, item.size, 1)),
        }
    }
    for (category, level, size, count) in &rows {
        let level = level.map_or("--archives", Level::name);
        println!("  {category:<26} {level:<11} {:>8}  ({count})", human(*size));
    }
    println!();
    for level in [Level::Light, Level::Build] {
        let total: u64 = items.iter().filter(|i| i.selected(level, false)).map(|i| i.size).sum();
        println!("  devclean xcode {:<6} frees {:>8}", level.name(), human(total));
    }
    let archives: u64 = items.iter().filter(|i| i.level.is_none()).map(|i| i.size).sum();
    if archives > 0 {
        println!(
            "  --archives adds        {:>8}  (older than {older_than_days} days; the newest of each app is kept)",
            human(archives)
        );
    }
    println!();
    println!("Add -n for a dry run.");
}

/// `.devclean.toml` files that were skipped, on stderr.
fn warn(scan: &scan::Scan) {
    for w in &scan.warnings {
        eprintln!("devclean: ignoring {w}");
    }
}

/// The table of `toolchains`: markers, then the paths of each level.
pub fn toolchains(registry: &Registry, json: bool) {
    if json {
        let list: Vec<Value> = registry
            .toolchains
            .iter()
            .map(|t| {
                let rules: Vec<Value> = t
                    .rules
                    .iter()
                    .map(|r| json!({ "level": r.level, "path": r.path, "deps": r.deps, "requires": r.requires }))
                    .collect();
                let source = match &t.source {
                    Source::Builtin => Value::Null,
                    Source::User(p) | Source::Project(p) => p.to_string_lossy().into(),
                };
                json!({
                    "name": t.name,
                    "markers": t.markers,
                    "rules": rules,
                    "anywhere": t.anywhere,
                    "origin": t.source.label(),
                    "source": source,
                })
            })
            .collect();
        print_json(&Value::Array(list));
        return;
    }
    for t in &registry.toolchains {
        let origin = match &t.source {
            Source::Builtin => String::new(),
            Source::User(p) | Source::Project(p) => format!("  ({})", display(p, None)),
        };
        println!("{:<10} {}{origin}", t.name, t.markers.join(", "));
        for level in [Level::Light, Level::Build, Level::All] {
            let paths: Vec<String> = t
                .rules
                .iter()
                .filter(|r| r.level == level)
                .map(|r| match &r.requires {
                    Some(req) => format!("{} (with {req})", r.path),
                    None => r.path.clone(),
                })
                .collect();
            if !paths.is_empty() {
                println!("  {:<8} {}", level.name(), paths.join("  "));
            }
        }
        if !t.anywhere.is_empty() {
            println!("  {:<8} {} (light, anywhere in the tree)", "anywhere", t.anywhere.join("  "));
        }
    }
}

/// `toolchains check`: validates a toolchain or configuration file and
/// prints it; with `on`, shows what it would delete there (a dry run at
/// level `all` with only that file's toolchains).
pub fn check_toolchains(file: &Path, on: Option<&Path>) -> Result<(), String> {
    let text = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let config = toolchains::parse_any(&text, Source::User(file.to_path_buf()))?;
    if !config.disable.is_empty() {
        println!("disables: {}", config.disable.join(", "));
    }
    let mut registry = Registry::default();
    registry.apply(config);
    println!("{} is valid: {} toolchain(s).", display(file, None), registry.toolchains.len());
    println!();
    toolchains(&registry, false);
    if let Some(dir) = on {
        println!();
        clean(&[dir.to_path_buf()], Level::All, true, &registry, false);
    }
    Ok(())
}

/// Writes a validated toolchain file into the user's configuration.
fn install(config_dir: &Path, name: &str, text: &str, force: bool) -> Result<(), String> {
    let dest = toolchains::user_toolchain_file(config_dir, name);
    if dest.exists() && !force {
        return Err(format!("You already have a toolchain {name} at {}; use --force to replace it", display(&dest, None)));
    }
    let dir = dest.parent().expect("a file in a directory");
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    std::fs::write(&dest, text).map_err(|e| format!("{}: {e}", dest.display()))?;
    println!("Saved {name} to {}.", display(&dest, None));
    if Registry::builtin().find(name).is_some() {
        println!("It replaces the built-in toolchain {name}.");
    }
    Ok(())
}

/// `toolchains new`: a toolchain from the command line.
pub fn new_toolchain(config_dir: &Path, spec: &ToolchainSpec, force: bool) -> Result<(), String> {
    let text = spec.to_toml()?;
    install(config_dir, &spec.name, &text, force)?;
    println!("Edit it to add more paths, or try it: devclean build -n <dir>");
    Ok(())
}

/// `toolchains add`: validates a file with one toolchain and installs it,
/// as it is (comments included), named after the toolchain.
pub fn add_toolchain(config_dir: &Path, file: &Path, force: bool) -> Result<(), String> {
    let text = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let toolchain = toolchains::parse_toolchain(&text, Source::User(file.to_path_buf()))?;
    install(config_dir, &toolchain.name, &text, force)
}

/// `toolchains remove`: deletes one of the user's toolchain files.
pub fn remove_toolchain(config_dir: &Path, name: &str) -> Result<(), String> {
    let file = toolchains::user_toolchain_file(config_dir, name);
    if !file.is_file() {
        let hint = if Registry::builtin().find(name).is_some() {
            format!("; to turn off the built-in one, add disable = [\"{name}\"] to {}", display(&config_dir.join("config.toml"), None))
        } else {
            String::new()
        };
        return Err(format!("You have no toolchain {name} in {}{hint}", display(&config_dir.join("toolchains"), None)));
    }
    std::fs::remove_file(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    println!("Removed {name} ({}).", display(&file, None));
    if Registry::builtin().find(name).is_some() {
        println!("The built-in toolchain {name} is in effect again.");
    }
    Ok(())
}
