//! Deleting: the only module that removes anything. Commands, and any other
//! front end, plan with `projects`, `git` and `xcode` and delete through these
//! functions, which check the safety rules again right before deleting, so a
//! plan that went stale (or was edited by a front end) cannot bypass them.

use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::fsutil::{self, ser_path};
use crate::git;
use crate::projects::Item;
use crate::xcode::{self, XItem};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// Deleted.
    Freed,
    /// A dry run: it would be deleted.
    WouldFree,
    /// Inside a repository, but the safety rule does not hold.
    Kept,
    /// Not touched: outside git, or a dirty worktree without `force`.
    Skipped,
    /// A worktree git knows about whose directory no longer exists.
    Stale,
    /// Deleting it failed; `reason` says why.
    Failed,
}

/// What happened to one path.
#[derive(Clone, Debug, Serialize)]
pub struct Outcome {
    #[serde(serialize_with = "ser_path")]
    pub path: PathBuf,
    pub size: u64,
    pub status: Status,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

impl Outcome {
    fn new(path: &Path, size: u64, status: Status, reason: Option<&str>) -> Outcome {
        Outcome { path: path.to_path_buf(), size, status, reason: reason.map(str::to_string) }
    }

    /// Bytes this outcome frees, or would free in a dry run.
    pub fn freed(&self) -> u64 {
        match self.status {
            Status::Freed | Status::WouldFree => self.size,
            _ => 0,
        }
    }
}

fn removed(path: &Path, size: u64, result: Result<(), String>) -> Outcome {
    match result {
        Ok(()) => Outcome::new(path, size, Status::Freed, None),
        Err(e) => Outcome::new(path, size, Status::Failed, Some(&e)),
    }
}

/// Deletes a path of a project plan (`projects::plan`), only if it is inside
/// a git repository, git ignores it and tracks nothing inside it, checked
/// again right before deleting.
pub fn project_item(item: &Item, dry: bool) -> Outcome {
    let path = &item.path;
    let in_git = git::repo_root(path).is_some();
    if !in_git {
        return Outcome::new(path, item.size, Status::Skipped, Some("outside git"));
    }
    if !item.safe {
        return Outcome::new(path, item.size, Status::Kept, Some("not gitignored"));
    }
    if dry {
        return Outcome::new(path, item.size, Status::WouldFree, None);
    }
    if !git::safe_to_delete(path) {
        return Outcome::new(path, item.size, Status::Kept, Some("not gitignored"));
    }
    removed(path, item.size, fsutil::remove(path).map_err(|e| e.to_string()))
}

/// Removes every extra worktree of `repo` (branches are kept), skipping
/// those with uncommitted changes unless `force`, then prunes the stale ones.
pub fn worktrees(repo: &Path, dry: bool, force: bool) -> Vec<Outcome> {
    let mut out = Vec::new();
    for wt in git::worktrees(repo) {
        if !wt.is_dir() {
            out.push(Outcome::new(&wt, 0, Status::Stale, None));
            continue;
        }
        if !force && git::is_dirty(&wt) {
            out.push(Outcome::new(&wt, 0, Status::Skipped, Some("dirty")));
            continue;
        }
        let size = fsutil::disk_usage(&wt);
        out.push(if dry {
            Outcome::new(&wt, size, Status::WouldFree, None)
        } else {
            removed(&wt, size, git::remove_worktree(repo, &wt))
        });
    }
    if !dry && !out.is_empty() {
        git::prune_worktrees(repo);
    }
    out
}

/// Deletes an item of an Xcode plan (`xcode::plan`, which already leaves out
/// the newest archive of each app and the newest device support of each
/// platform); simulators go through `xcrun simctl`.
pub fn xcode_item(item: &XItem, dry: bool) -> Outcome {
    if dry {
        return Outcome::new(&item.path, item.size, Status::WouldFree, None);
    }
    removed(&item.path, item.size, xcode::remove(item))
}
