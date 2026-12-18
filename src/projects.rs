//! What each toolchain regenerates, by level, and the plan of what to delete
//! in each repository.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use rayon::prelude::*;

use crate::fsutil::{self, children, exists};
use crate::git;
use crate::level::Level;
use crate::scan::Scan;
use crate::toolchains::{self, Toolchain};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Category {
    /// Caches and build output of a toolchain, by its name.
    Tool(&'static str),
    /// Dependencies of any toolchain (level `all`).
    Deps,
}

impl Category {
    pub fn name(self) -> &'static str {
        match self {
            Category::Tool(name) => name,
            Category::Deps => "deps",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub category: Category,
    pub path: PathBuf,
}

/// The existing paths that match a rule's pattern below `dir`.
fn expand(dir: &Path, pattern: &str) -> Vec<PathBuf> {
    let mut paths = vec![dir.to_path_buf()];
    for segment in pattern.split('/') {
        paths = if segment.contains('*') {
            paths
                .iter()
                .flat_map(|p| children(p))
                .filter(|c| c.file_name().is_some_and(|n| toolchains::glob(segment, &n.to_string_lossy())))
                .collect()
        } else {
            paths.into_iter().map(|p| p.join(segment)).filter(|p| exists(p)).collect()
        };
    }
    paths
}

/// The existing paths that `level` removes from a project of `toolchain` in
/// `dir`. Paths inside others are dropped later, by `plan`.
pub fn candidates(toolchain: &Toolchain, dir: &Path, level: Level) -> Vec<Candidate> {
    let mut out = Vec::new();
    for rule in toolchain.rules.iter().filter(|r| r.level <= level) {
        let category = if rule.deps { Category::Deps } else { Category::Tool(toolchain.name) };
        for path in expand(dir, rule.path) {
            if rule.requires.is_none_or(|f| path.join(f).exists()) {
                out.push(Candidate { category, path });
            }
        }
    }
    out
}

#[derive(Clone, Debug)]
pub struct Item {
    pub category: Category,
    pub path: PathBuf,
    pub size: u64,
    /// The safety rule holds: git ignores it and tracks nothing inside it.
    pub safe: bool,
}

#[derive(Debug)]
pub struct RepoPlan {
    /// None for projects outside any git repository, which are never cleaned.
    pub repo: Option<PathBuf>,
    pub items: Vec<Item>,
}

impl RepoPlan {
    /// Bytes that can be deleted.
    pub fn reclaimable(&self) -> u64 {
        self.items.iter().filter(|i| i.safe).map(|i| i.size).sum()
    }

    /// Bytes kept because the safety rule does not hold.
    pub fn kept(&self) -> u64 {
        self.items.iter().filter(|i| !i.safe).map(|i| i.size).sum()
    }

    pub fn total(&self) -> u64 {
        self.items.iter().map(|i| i.size).sum()
    }
}

/// Every candidate of `level` with its size and safety, grouped by repository
/// (largest first; projects outside git last). A path inside another
/// candidate is dropped, and so are empty ones.
pub fn plan(scan: &Scan, level: Level) -> Vec<RepoPlan> {
    let mut all: Vec<Candidate> = scan
        .projects
        .iter()
        .filter_map(|(name, dir)| toolchains::find(name).map(|t| candidates(t, dir, level)))
        .flatten()
        .collect();
    // caches found anywhere are all `light`
    all.extend(scan.caches.iter().filter(|(_, p)| exists(p)).map(|(name, p)| Candidate {
        category: Category::Tool(name),
        path: p.clone(),
    }));
    all.sort_by(|a, b| a.path.cmp(&b.path));

    // sorted by components, a directory comes right before what it contains
    let mut outer: Vec<Candidate> = Vec::new();
    for c in all {
        if outer.last().is_some_and(|last| c.path.starts_with(&last.path)) {
            continue;
        }
        outer.push(c);
    }

    let items: Vec<(Option<PathBuf>, Item)> = outer
        .into_par_iter()
        .map(|c| {
            let repo = git::repo_root(&c.path);
            let safe = repo.is_some() && git::safe_to_delete(&c.path);
            let size = fsutil::disk_usage(&c.path);
            (repo, Item { category: c.category, path: c.path, size, safe })
        })
        .filter(|(_, item)| item.size > 0)
        .collect();

    let mut by_repo: BTreeMap<Option<PathBuf>, Vec<Item>> = BTreeMap::new();
    for (repo, item) in items {
        by_repo.entry(repo).or_default().push(item);
    }
    let mut plans: Vec<RepoPlan> =
        by_repo.into_iter().map(|(repo, items)| RepoPlan { repo, items }).collect();
    plans.sort_by_key(|p| (p.repo.is_none(), std::cmp::Reverse(p.total())));
    plans
}
