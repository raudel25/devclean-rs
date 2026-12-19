//! What each toolchain regenerates, by level, and the plan of what to delete
//! in each repository.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use rayon::prelude::*;

use serde::Serialize;

use crate::fsutil::{self, children, exists, ser_opt_path, ser_path};
use crate::git;
use crate::level::Level;
use crate::scan::Scan;
use crate::toolchains::{self, Toolchain};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    /// The toolchain's name, `deps` for dependencies, and where the rule
    /// comes from unless it is built in (`Toolchain::category`).
    pub category: String,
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
        let category = toolchain.category(rule.deps);
        for path in expand(dir, &rule.path) {
            if rule.requires.as_ref().is_none_or(|f| path.join(f).exists()) {
                out.push(Candidate { category: category.clone(), path });
            }
        }
    }
    out
}

#[derive(Clone, Debug, Serialize)]
pub struct Item {
    pub category: String,
    #[serde(serialize_with = "ser_path")]
    pub path: PathBuf,
    pub size: u64,
    /// The safety rule holds: git ignores it and tracks nothing inside it.
    pub safe: bool,
}

#[derive(Debug, Serialize)]
pub struct RepoPlan {
    /// None for projects outside any git repository, which are never cleaned.
    #[serde(serialize_with = "ser_opt_path")]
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
    let mut all: Vec<Candidate> =
        scan.projects.iter().flat_map(|(toolchain, dir)| candidates(toolchain, dir, level)).collect();
    // caches found anywhere are all `light`
    all.extend(scan.caches.iter().filter(|(_, p)| exists(p)).map(|(toolchain, p)| Candidate {
        category: toolchain.category(false),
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
