//! Walks directories looking for projects (by their marker files) and git
//! repositories. It does not descend into what a project generates (its
//! rules in `toolchains`), hidden directories, virtualenvs, bundles or system
//! directories, and stays on the file system of the root. A `.devclean.toml`
//! changes the toolchains of its tree (also one above the root).

use std::collections::BTreeSet;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rayon::prelude::*;

use crate::fsutil;
use crate::toolchains::{self, PROJECT_FILE, Registry, Toolchain};

/// Never descended into, whatever project they are in: they hold other
/// people's projects.
const PRUNE_NAMES: &[&str] = &["node_modules", "Pods", "vendor"];

/// Bundles that look like directories but are not projects.
const PRUNE_SUFFIXES: &[&str] = &[".app", ".xcarchive", ".framework", ".bundle", ".photoslibrary"];

/// Absolute directories skipped when scanning from `/` or from home.
const SYSTEM_DIRS: &[&str] = &[
    "/System", "/Library", "/Applications", "/private", "/usr", "/bin", "/sbin", "/opt", "/nix",
    "/proc", "/sys", "/dev", "/var", "/etc", "/boot", "/run", "/snap", "/Volumes", "/cores",
];

/// Relative to home.
const HOME_SYSTEM_DIRS: &[&str] = &["Library", "snap", "go/pkg"];

#[derive(Debug, Default)]
pub struct Scan {
    /// Project directories, with their toolchain.
    pub projects: Vec<(Arc<Toolchain>, PathBuf)>,
    /// Directories with a `.git` (a repository, submodule or worktree).
    pub repos: BTreeSet<PathBuf>,
    /// Caches that can be anywhere (`__pycache__`), with their toolchain.
    pub caches: Vec<(Arc<Toolchain>, PathBuf)>,
    /// `.devclean.toml` files that could not be used, and why.
    pub warnings: Vec<String>,
}

impl Scan {
    pub fn merge(mut self, other: Scan) -> Scan {
        self.projects.extend(other.projects);
        self.repos.extend(other.repos);
        self.caches.extend(other.caches);
        self.warnings.extend(other.warnings);
        self
    }
}

impl Scan {
    /// Repositories to look for worktrees in: every one found, plus the one
    /// that holds each root, except linked worktrees (they belong to their
    /// main one).
    pub fn main_repos(&self, roots: &[PathBuf]) -> Vec<PathBuf> {
        let mut repos: Vec<PathBuf> = self.repos.iter().cloned().collect();
        for root in roots {
            let holder = if root.join(".git").exists() { Some(root.clone()) } else { crate::git::repo_root(root) };
            repos.extend(holder);
        }
        repos.sort();
        repos.dedup();
        repos.into_par_iter().filter(|r| !crate::git::is_linked_worktree(r)).collect()
    }
}

pub fn scan_all(roots: &[PathBuf], registry: &Registry) -> Scan {
    let mut scan = roots.iter().map(|r| scan_dir(r, registry)).fold(Scan::default(), Scan::merge);
    scan.warnings.sort();
    scan.warnings.dedup();
    scan
}

/// Scans one directory tree.
pub fn scan_dir(root: &Path, registry: &Registry) -> Scan {
    let mut system: Vec<PathBuf> = SYSTEM_DIRS.iter().map(PathBuf::from).collect();
    if let Some(home) = fsutil::home() {
        system.extend(HOME_SYSTEM_DIRS.iter().map(|d| home.join(d)));
    }
    let Ok(meta) = root.metadata() else { return Scan::default() };

    // project files above the root apply to it too, the nearest last
    let mut warnings = Vec::new();
    let mut registry = registry.clone();
    let above: Vec<&Path> = root.ancestors().skip(1).collect();
    for dir in above.into_iter().rev() {
        let file = dir.join(PROJECT_FILE);
        if file.is_file() {
            match registry.with_project_file(&file) {
                Ok(r) => registry = r,
                Err(e) => warnings.push(e),
            }
        }
    }

    let walker = Walker { device: meta.dev(), system };
    let mut scan = walker.visit(root, &Arc::new(registry));
    scan.warnings.extend(warnings);
    scan
}

struct Walker {
    device: u64,
    system: Vec<PathBuf>,
}

impl Walker {
    fn visit(&self, dir: &Path, registry: &Arc<Registry>) -> Scan {
        let mut scan = Scan::default();
        let mut files = Vec::new();
        let mut dirs = Vec::new();
        let Ok(entries) = std::fs::read_dir(dir) else { return scan };
        for entry in entries.flatten() {
            let Ok(kind) = entry.file_type() else { continue };
            let name = entry.file_name().to_string_lossy().into_owned();
            if kind.is_dir() {
                dirs.push(name);
            } else if kind.is_file() {
                files.push(name);
            }
        }

        let mut registry = Arc::clone(registry);
        if files.iter().any(|f| f == PROJECT_FILE) {
            match registry.with_project_file(&dir.join(PROJECT_FILE)) {
                Ok(r) => registry = Arc::new(r),
                Err(e) => scan.warnings.push(e),
            }
        }

        if files.iter().chain(&dirs).any(|n| n == ".git") {
            scan.repos.insert(dir.to_path_buf());
        }
        let found: Vec<&Arc<Toolchain>> = registry.toolchains.iter().filter(|t| is_project(t, dir, &files)).collect();
        for t in &found {
            scan.projects.push((Arc::clone(t), dir.to_path_buf()));
        }

        let children: Vec<PathBuf> = dirs
            .iter()
            .filter_map(|name| {
                let path = dir.join(name);
                if let Some(t) = registry.anywhere(name) {
                    scan.caches.push((Arc::clone(t), path));
                    return None;
                }
                self.descend(name, &path, &found).then_some(path)
            })
            .collect();

        children.par_iter().map(|c| self.visit(c, &registry)).reduce(Scan::default, Scan::merge).merge(scan)
    }

    fn descend(&self, name: &str, path: &Path, projects: &[&Arc<Toolchain>]) -> bool {
        !(name.starts_with('.')
            || PRUNE_NAMES.contains(&name)
            || PRUNE_SUFFIXES.iter().any(|s| name.ends_with(s))
            || projects.iter().any(|t| t.generates(name))
            || path.join("pyvenv.cfg").exists()
            || self.system.iter().any(|d| d == path)
            || path.symlink_metadata().is_ok_and(|m| m.dev() != self.device))
    }
}

/// True when `dir` holds one of the markers of the toolchain.
fn is_project(toolchain: &Toolchain, dir: &Path, files: &[String]) -> bool {
    toolchain.markers.iter().any(|m| {
        if m.contains('/') {
            dir.join(m).is_file()
        } else {
            files.iter().any(|f| toolchains::glob(m, f))
        }
    })
}
