//! Disk usage, deletion and path display.

use std::collections::HashSet;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use walkdir::WalkDir;

/// Bytes a path takes on disk (allocated blocks, like `du`). Symlinks are not
/// followed and hard links are counted once.
pub fn disk_usage(path: &Path) -> u64 {
    let mut seen = HashSet::new();
    let mut total = 0;
    for entry in WalkDir::new(path).follow_links(false).into_iter().flatten() {
        let Ok(meta) = entry.metadata() else { continue };
        if !meta.is_dir() && meta.nlink() > 1 && !seen.insert((meta.dev(), meta.ino())) {
            continue;
        }
        total += meta.blocks() * 512;
    }
    total
}

/// `1.5G`, `340M`, `12K` or `-` for nothing.
pub fn human(bytes: u64) -> String {
    const K: u64 = 1024;
    let kb = bytes.div_ceil(K);
    if kb >= K * K {
        format!("{:.1}G", kb as f64 / (K * K) as f64)
    } else if kb >= K {
        format!("{}M", kb / K)
    } else if kb > 0 {
        format!("{kb}K")
    } else {
        "-".into()
    }
}

/// Deletes a file, a symlink (not its target) or a whole directory.
pub fn remove(path: &Path) -> io::Result<()> {
    if path.symlink_metadata()?.is_dir() {
        std::fs::remove_dir_all(path)
    } else {
        std::fs::remove_file(path)
    }
}

/// True when something is at the path, even a broken symlink.
pub fn exists(path: &Path) -> bool {
    path.symlink_metadata().is_ok()
}

pub fn home() -> Option<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from)
}

/// The path relative to `base` when it is inside it, else with `~` for the
/// home directory.
pub fn display(path: &Path, base: Option<&Path>) -> String {
    if let Some(rel) = base.and_then(|b| path.strip_prefix(b).ok()) {
        if !rel.as_os_str().is_empty() {
            return rel.display().to_string();
        }
    }
    if let Some(rel) = home().and_then(|h| path.strip_prefix(h).ok().map(Path::to_path_buf)) {
        return if rel.as_os_str().is_empty() { "~".into() } else { format!("~/{}", rel.display()) };
    }
    path.display().to_string()
}

/// Serializes a path as a string, lossily when it is not UTF-8 (JSON output).
pub fn ser_path<S: serde::Serializer>(path: &Path, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(&path.to_string_lossy())
}

pub fn ser_opt_path<S: serde::Serializer>(path: &Option<PathBuf>, s: S) -> Result<S::Ok, S::Error> {
    match path {
        Some(p) => ser_path(p, s),
        None => s.serialize_none(),
    }
}

/// Entries of a directory (sorted), empty when it cannot be read.
pub fn children(dir: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = match std::fs::read_dir(dir) {
        Ok(entries) => entries.flatten().map(|e| e.path()).collect(),
        Err(_) => Vec::new(),
    };
    out.sort();
    out
}

/// Subdirectories of a directory (sorted), not following symlinks.
pub fn subdirs(dir: &Path) -> Vec<PathBuf> {
    children(dir)
        .into_iter()
        .filter(|p| p.symlink_metadata().is_ok_and(|m| m.is_dir()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn human_sizes() {
        assert_eq!(human(0), "-");
        assert_eq!(human(1), "1K");
        assert_eq!(human(2048), "2K");
        assert_eq!(human(5 * 1024 * 1024), "5M");
        assert_eq!(human(3 * 1024 * 1024 * 1024 / 2), "1.5G");
    }

    #[test]
    fn display_relative_to_base() {
        let base = Path::new("/a/b");
        assert_eq!(display(Path::new("/a/b/c/d"), Some(base)), "c/d");
    }
}
