//! The commands: what they print and what they delete.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rayon::prelude::*;

use crate::fsutil::{self, display, human};
use crate::git;
use crate::level::Level;
use crate::projects::{self, RepoPlan};
use crate::scan;
use crate::toolchains::{self, TOOLCHAINS};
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

/// The name of a repository: relative to the root, or the root's own name.
fn repo_label(repo: &Path, base: Option<&Path>) -> String {
    if base == Some(repo) {
        return repo.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| display(repo, None));
    }
    display(repo, base)
}

/// Repositories to look for worktrees in: every one found, plus the one that
/// holds each root, except linked worktrees (they belong to their main one).
fn main_repos(roots: &[PathBuf], scan: &scan::Scan) -> Vec<PathBuf> {
    let mut repos: Vec<PathBuf> = scan.repos.iter().cloned().collect();
    for root in roots {
        let holder = if root.join(".git").exists() { Some(root.clone()) } else { git::repo_root(root) };
        repos.extend(holder);
    }
    repos.sort();
    repos.dedup();
    repos.into_par_iter().filter(|r| !git::is_linked_worktree(r)).collect()
}

pub fn report(roots: &[PathBuf]) {
    let base = base(roots);
    println!("Scanning {} — reclaimable at level 'all', by category:", roots_label(roots));
    println!();

    let scan = scan::scan_all(roots);
    let plans = projects::plan(&scan, Level::All);
    let worktrees: BTreeMap<PathBuf, usize> = main_repos(roots, &scan)
        .into_par_iter()
        .map(|r| {
            let n = git::worktrees(&r).len();
            (r, n)
        })
        .filter(|(_, n)| *n > 0)
        .collect();

    let mut total = 0;
    let mut shown = 0;
    for plan in &plans {
        match &plan.repo {
            Some(repo) => {
                total += plan.reclaimable();
                shown += 1;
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
    let with_items: Vec<&PathBuf> = plans.iter().filter_map(|p| p.repo.as_ref()).collect();
    for (repo, n) in worktrees.iter().filter(|(r, _)| !with_items.contains(r)) {
        shown += 1;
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
        *sizes.entry(item.category.name()).or_default() += item.size;
    }
    for (category, size) in sizes {
        println!("  {category:<24} {:>8}", human(size));
    }
}

pub fn clean(roots: &[PathBuf], level: Level, dry: bool) {
    let base = base(roots);
    if dry {
        println!("DRY RUN — nothing will be deleted.");
    }
    println!("Cleaning {} at level '{}'.", roots_label(roots), level.name());
    println!();

    let scan = scan::scan_all(roots);
    let plans = projects::plan(&scan, level);
    let mut freed = 0;
    for plan in &plans {
        let Some(repo) = &plan.repo else {
            println!("outside git — skipped ({} paths, {})", plan.items.len(), human(plan.total()));
            for item in &plan.items {
                println!("    skipped     {:<55} {:>8}", display(&item.path, base), human(item.size));
            }
            println!();
            continue;
        };
        println!("{}", repo_label(repo, base));
        for item in &plan.items {
            let rel = display(&item.path, Some(repo));
            if !item.safe {
                println!("    kept        {rel:<55} not gitignored");
            } else if dry {
                freed += item.size;
                println!("    would free  {rel:<55} {:>8}", human(item.size));
            } else {
                match fsutil::remove(&item.path) {
                    Ok(()) => {
                        freed += item.size;
                        println!("    freed       {rel:<55} {:>8}", human(item.size));
                    }
                    Err(e) => println!("    failed      {rel:<55} {e}"),
                }
            }
        }
        println!();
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

pub fn worktrees(roots: &[PathBuf], dry: bool, force: bool) {
    let base = base(roots);
    if dry {
        println!("DRY RUN — nothing will be deleted.");
    }
    println!("Removing extra git worktrees under {}.", roots_label(roots));
    println!();

    let scan = scan::scan_all(roots);
    let mut freed = 0;
    let mut found = false;
    for repo in main_repos(roots, &scan) {
        let list = git::worktrees(&repo);
        if list.is_empty() {
            continue;
        }
        found = true;
        println!("{}", repo_label(&repo, base));
        for wt in list {
            let shown = display(&wt, None);
            if !wt.is_dir() {
                println!("    stale       {shown}");
                continue;
            }
            if !force && git::is_dirty(&wt) {
                println!("    skipped     {shown:<55} dirty (use --force)");
                continue;
            }
            let size = fsutil::disk_usage(&wt);
            if dry {
                freed += size;
                println!("    would free  {shown:<55} {:>8}", human(size));
                continue;
            }
            match git::remove_worktree(&repo, &wt) {
                Ok(()) => {
                    freed += size;
                    println!("    freed       {shown:<55} {:>8}", human(size));
                }
                Err(e) => println!("    failed      {shown:<55} {e}"),
            }
        }
        if !dry {
            git::prune_worktrees(&repo);
        }
        println!();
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
}

pub fn xcode(library: &Path, options: &XcodeOptions) {
    let age = Duration::from_secs(options.older_than_days * 24 * 60 * 60);
    let items = xcode::plan(library, age, true);
    let Some(level) = options.level else {
        xcode_report(library, &items, options.older_than_days);
        return;
    };

    if options.dry {
        println!("DRY RUN — nothing will be deleted.");
    } else if xcode::xcode_running() {
        println!("Warning: Xcode is running; it may recreate or hold some of these files.");
    }
    println!(
        "Cleaning Xcode data at level '{}'{}.",
        level.name(),
        if options.archives { format!(", with archives older than {} days", options.older_than_days) } else { String::new() }
    );
    println!();

    let mut freed = 0;
    let mut any = false;
    for item in items.iter().filter(|i| i.selected(level, options.archives)) {
        any = true;
        let shown = display(&item.path, Some(library));
        let label = format!("{:<24} {}", item.category, shown);
        if options.dry {
            freed += item.size;
            println!("    would free  {label:<79} {:>8}", human(item.size));
            continue;
        }
        match xcode::remove(item) {
            Ok(()) => {
                freed += item.size;
                println!("    freed       {label:<79} {:>8}", human(item.size));
            }
            Err(e) => println!("    failed      {label:<79} {e}"),
        }
    }
    if !any {
        println!("Nothing to clean.");
        return;
    }
    println!();
    println!("{} {}.", if options.dry { "Would free" } else { "Freed" }, human(freed));
}

fn xcode_report(library: &Path, items: &[xcode::XItem], older_than_days: u64) {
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

/// The table of `toolchains`: markers, then the paths of each level.
pub fn toolchains() {
    for t in TOOLCHAINS {
        println!("{:<10} {}", t.name, t.markers.join(", "));
        for level in [Level::Light, Level::Build, Level::All] {
            let paths: Vec<&str> = t.rules.iter().filter(|r| r.level == level).map(|r| r.path).collect();
            if !paths.is_empty() {
                println!("  {:<8} {}", level.name(), paths.join("  "));
            }
        }
    }
    let anywhere: Vec<String> = toolchains::ANYWHERE.iter().map(|(n, t)| format!("{n} ({t})")).collect();
    println!();
    println!("Anywhere in a tree, at level light: {}.", anywhere.join(", "));
}
