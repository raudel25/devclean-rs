//! Xcode data in `~/Library` (macOS). Nothing here is in git, so each kind of
//! data has its own rule: what Xcode regenerates by itself, what it downloads
//! again when needed, and archives, which are only deleted when asked.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime};

use rayon::prelude::*;

use serde::Serialize;

use crate::fsutil::{self, exists, ser_path, subdirs};
use crate::level::Level;

pub const PLATFORMS: &[&str] = &["iOS", "watchOS", "tvOS", "visionOS", "macOS"];

#[derive(Clone, Debug, Serialize)]
pub struct XItem {
    pub category: &'static str,
    #[serde(serialize_with = "ser_path")]
    pub path: PathBuf,
    /// The lowest level that deletes it; None for archives (`--archives`).
    pub level: Option<Level>,
    /// Simulators are deleted with `xcrun simctl delete <udid>`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub udid: Option<String>,
    pub size: u64,
}

impl XItem {
    fn new(category: &'static str, path: PathBuf, level: Option<Level>) -> XItem {
        XItem { category, path, level, udid: None, size: 0 }
    }

    /// True when cleaning at `level` (with `--archives` or not) deletes it.
    pub fn selected(&self, level: Level, archives: bool) -> bool {
        match self.level {
            Some(l) => l <= level,
            None => archives,
        }
    }
}

/// Everything that can be deleted, with sizes. `library` is `~/Library`;
/// archives older than `archive_age` are included (except the newest of each
/// app); `simulators` asks `xcrun simctl` for unavailable simulators.
pub fn plan(library: &Path, archive_age: Duration, simulators: bool) -> Vec<XItem> {
    let developer = library.join("Developer");
    let xcode = developer.join("Xcode");
    let mut items = Vec::new();

    derived_data(&xcode.join("DerivedData"), &mut items);
    for (category, path) in [
        ("simulator caches", developer.join("CoreSimulator/Caches")),
        ("simulator logs", library.join("Logs/CoreSimulator")),
        ("swiftui previews", xcode.join("UserData/Previews")),
        ("device logs", xcode.join("iOS Device Logs")),
    ] {
        if exists(&path) {
            items.push(XItem::new(category, path, Some(Level::Light)));
        }
    }

    let docs = xcode.join("DocumentationCache");
    if exists(&docs) {
        items.push(XItem::new("documentation cache", docs, Some(Level::Build)));
    }
    device_support(&xcode, &mut items);
    if simulators {
        items.extend(unavailable_simulators(&developer));
    }

    archives(&xcode.join("Archives"), archive_age, SystemTime::now(), &mut items);

    items.par_iter_mut().for_each(|i| i.size = fsutil::disk_usage(&i.path));
    items.retain(|i| i.size > 0);
    items
}

/// A DerivedData folder whose workspace no longer exists is orphaned
/// (`light`); the others are rebuilt on the next build (`build`).
fn derived_data(dir: &Path, items: &mut Vec<XItem>) {
    for entry in subdirs(dir) {
        let workspace = workspace_path(&entry.join("info.plist"));
        let orphaned = workspace.is_some_and(|w| !Path::new(&w).exists());
        items.push(if orphaned {
            XItem::new("derived data (orphaned)", entry, Some(Level::Light))
        } else {
            XItem::new("derived data", entry, Some(Level::Build))
        });
    }
}

fn workspace_path(info: &Path) -> Option<String> {
    let value = plist::Value::from_file(info).ok()?;
    value.as_dictionary()?.get("WorkspacePath")?.as_string().map(str::to_string)
}

/// Keeps the newest OS version of each platform; the rest is downloaded again
/// when a device with that version is connected.
fn device_support(xcode: &Path, items: &mut Vec<XItem>) {
    for platform in PLATFORMS {
        let entries: Vec<(PathBuf, Option<Vec<u32>>)> = subdirs(&xcode.join(format!("{platform} DeviceSupport")))
            .into_iter()
            .map(|p| {
                let v = p.file_name().and_then(|n| os_version(&n.to_string_lossy()));
                (p, v)
            })
            .collect();
        let Some(newest) = entries.iter().filter_map(|(_, v)| v.clone()).max() else { continue };
        for (path, version) in entries {
            if version.is_some_and(|v| v < newest) {
                items.push(XItem::new("device support", path, Some(Level::Build)));
            }
        }
    }
}

/// The OS version in a DeviceSupport folder name, such as `17.0.3` in
/// `iPhone14,2 17.0.3 (21A360)` or `16.4` in `16.4 (20E247) arm64e`.
pub fn os_version(name: &str) -> Option<Vec<u32>> {
    name.split_whitespace().find_map(|token| {
        if token.contains(',') {
            return None;
        }
        let parts: Option<Vec<u32>> = token.split('.').map(|x| x.parse().ok()).collect();
        parts.filter(|p| p.len() >= 2)
    })
}

/// Simulators whose runtime is no longer installed.
fn unavailable_simulators(developer: &Path) -> Vec<XItem> {
    let Ok(out) = Command::new("xcrun")
        .args(["simctl", "list", "devices", "unavailable", "-j"])
        .stderr(Stdio::null())
        .output()
    else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    let Ok(json) = serde_json::from_slice::<serde_json::Value>(&out.stdout) else { return Vec::new() };
    let mut items = Vec::new();
    let runtimes = json.get("devices").and_then(|d| d.as_object());
    for device in runtimes.into_iter().flat_map(|r| r.values()).filter_map(|v| v.as_array()).flatten() {
        let Some(udid) = device.get("udid").and_then(|u| u.as_str()) else { continue };
        let path = device
            .get("dataPath")
            .and_then(|p| p.as_str())
            .and_then(|p| Path::new(p).parent().map(Path::to_path_buf))
            .unwrap_or_else(|| developer.join("CoreSimulator/Devices").join(udid));
        let mut item = XItem::new("unavailable simulators", path, Some(Level::Build));
        item.udid = Some(udid.to_string());
        items.push(item);
    }
    items
}

/// Archives hold the dSYMs that symbolicate crash reports of released
/// builds: only those older than `age` are candidates, and the newest of
/// each app is always kept.
fn archives(dir: &Path, age: Duration, now: SystemTime, items: &mut Vec<XItem>) {
    let mut by_app: BTreeMap<String, Vec<(SystemTime, PathBuf)>> = BTreeMap::new();
    for day in subdirs(dir) {
        for archive in subdirs(&day) {
            if archive.extension().is_none_or(|e| e != "xcarchive") {
                continue;
            }
            let (name, created) = archive_info(&archive);
            by_app.entry(name).or_default().push((created, archive));
        }
    }
    for mut list in by_app.into_values() {
        list.sort_by_key(|(created, _)| std::cmp::Reverse(*created));
        for (created, path) in list.into_iter().skip(1) {
            if now.duration_since(created).is_ok_and(|d| d >= age) {
                items.push(XItem::new("archives", path, None));
            }
        }
    }
}

/// The app name and creation date of an archive, from its Info.plist, or
/// from its folder name and modification time.
fn archive_info(archive: &Path) -> (String, SystemTime) {
    let dict = plist::Value::from_file(archive.join("Info.plist")).ok().and_then(|v| v.into_dictionary());
    let name = dict
        .as_ref()
        .and_then(|d| d.get("Name"))
        .and_then(|n| n.as_string())
        .map(str::to_string)
        .unwrap_or_else(|| {
            // "Runner 12-3-25, 10.02.xcarchive" -> "Runner"
            let stem = archive.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            stem.rsplitn(3, ' ').last().unwrap_or(&stem).to_string()
        });
    let created = dict
        .as_ref()
        .and_then(|d| d.get("CreationDate"))
        .and_then(|d| d.as_date())
        .map(SystemTime::from)
        .or_else(|| archive.metadata().and_then(|m| m.modified()).ok())
        .unwrap_or(SystemTime::UNIX_EPOCH);
    (name, created)
}

/// Deletes one item: simulators through `simctl`, the rest from disk. An
/// archive's day folder is removed too when it becomes empty.
pub fn remove(item: &XItem) -> Result<(), String> {
    if let Some(udid) = &item.udid {
        let out = Command::new("xcrun")
            .args(["simctl", "delete", udid])
            .output()
            .map_err(|e| e.to_string())?;
        return if out.status.success() {
            Ok(())
        } else {
            Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
        };
    }
    fsutil::remove(&item.path).map_err(|e| e.to_string())?;
    if item.level.is_none()
        && let Some(day) = item.path.parent()
    {
        let _ = std::fs::remove_dir(day);
    }
    Ok(())
}

pub fn xcode_running() -> bool {
    Command::new("pgrep")
        .args(["-x", "Xcode"])
        .stdout(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_of_device_support_folders() {
        assert_eq!(os_version("iPhone14,2 17.0.3 (21A360)"), Some(vec![17, 0, 3]));
        assert_eq!(os_version("16.4 (20E247) arm64e"), Some(vec![16, 4]));
        assert_eq!(os_version("Watch6,1 10.1 (21S71)"), Some(vec![10, 1]));
        assert_eq!(os_version("something else"), None);
        assert!(os_version("17.0") < os_version("17.0.3"));
    }
}
