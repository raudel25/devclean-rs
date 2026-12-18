//! The safety rule and the worktrees, through the `git` command.

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

fn git(dir: &Path) -> Command {
    let mut cmd = Command::new("git");
    cmd.arg("-C").arg(dir).stdin(Stdio::null()).stderr(Stdio::null());
    cmd
}

fn output(cmd: &mut Command) -> Option<Output> {
    cmd.output().ok().filter(|o| o.status.success())
}

/// The nearest directory above `path` that has a `.git`.
pub fn repo_root(path: &Path) -> Option<PathBuf> {
    path.ancestors().skip(1).find(|a| a.join(".git").exists()).map(Path::to_path_buf)
}

/// The safety rule: git ignores the path and tracks nothing inside it.
/// False outside a repository.
pub fn safe_to_delete(path: &Path) -> bool {
    let (Some(dir), Some(base)) = (path.parent(), path.file_name()) else { return false };
    let ignored = git(dir)
        .args(["check-ignore", "-q", "--"])
        .arg(base)
        .stdout(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    if !ignored {
        return false;
    }
    match output(git(dir).args(["ls-files", "--"]).arg(base)) {
        Some(out) => out.stdout.is_empty(),
        None => false,
    }
}

/// True for a linked worktree (made by `git worktree add`), whose worktrees
/// belong to its main repository.
pub fn is_linked_worktree(dir: &Path) -> bool {
    let Some(out) = output(git(dir).args([
        "rev-parse",
        "--path-format=absolute",
        "--git-dir",
        "--git-common-dir",
    ])) else {
        return false;
    };
    let text = String::from_utf8_lossy(&out.stdout);
    let mut lines = text.lines();
    matches!((lines.next(), lines.next()), (Some(a), Some(b)) if a != b)
}

/// Every worktree of the repository except the main one.
pub fn worktrees(repo: &Path) -> Vec<PathBuf> {
    let Some(out) = output(git(repo).args(["worktree", "list", "--porcelain"])) else {
        return Vec::new();
    };
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| l.strip_prefix("worktree "))
        .skip(1)
        .map(PathBuf::from)
        .collect()
}

/// True when the worktree has uncommitted changes or untracked files.
pub fn is_dirty(worktree: &Path) -> bool {
    output(git(worktree).args(["status", "--porcelain"])).is_none_or(|o| !o.stdout.is_empty())
}

pub fn remove_worktree(repo: &Path, worktree: &Path) -> Result<(), String> {
    let out = git(repo)
        .args(["worktree", "remove", "--force"])
        .arg(worktree)
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

pub fn prune_worktrees(repo: &Path) {
    let _ = git(repo).args(["worktree", "prune"]).status();
}
