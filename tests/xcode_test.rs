//! Xcode rules on a fake ~/Library. Pure file system, so they run on Linux too.

use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime};

use devclean_rs::level::Level;
use devclean_rs::xcode;

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn plist(entries: &[(&str, &str)]) -> String {
    let body: String = entries.iter().map(|(k, v)| format!("<key>{k}</key>{v}")).collect();
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\"><dict>{body}</dict></plist>"
    )
}

fn names(items: &[xcode::XItem], library: &Path) -> Vec<(String, String, Option<Level>)> {
    let mut out: Vec<_> = items
        .iter()
        .map(|i| {
            let rel = i.path.strip_prefix(library).unwrap().display().to_string();
            (i.category.to_string(), rel, i.level)
        })
        .collect();
    out.sort_by(|a, b| a.1.cmp(&b.1));
    out
}

const DAY: u64 = 24 * 60 * 60;

fn date(days_ago: u64) -> String {
    let t = SystemTime::now() - Duration::from_secs(days_ago * DAY);
    let secs = t.duration_since(SystemTime::UNIX_EPOCH).unwrap().as_secs();
    // seconds -> civil date (UTC), enough for a plist <date>
    let days = secs / DAY;
    let (y, m, d) = civil(days as i64);
    format!("<date>{y:04}-{m:02}-{d:02}T00:00:00Z</date>")
}

fn civil(z: i64) -> (i64, u32, u32) {
    let z = z + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

#[test]
fn xcode_rules() {
    let tmp = tempfile::tempdir().unwrap();
    let lib = tmp.path().canonicalize().unwrap();
    let xc = lib.join("Developer/Xcode");
    let existing = lib.join("Projects/App.xcodeproj");
    fs::create_dir_all(&existing).unwrap();

    // DerivedData: one orphaned, one alive, one cache without info.plist
    let ws = |p: &Path| plist(&[("WorkspacePath", &format!("<string>{}</string>", p.display()))]);
    write(&xc.join("DerivedData/Gone-abc/info.plist"), &ws(&lib.join("Projects/Gone.xcodeproj")));
    write(&xc.join("DerivedData/App-def/info.plist"), &ws(&existing));
    write(&xc.join("DerivedData/ModuleCache.noindex/x"), "x");

    // device support: only the newest version of each platform is kept
    write(&xc.join("iOS DeviceSupport/iPhone14,2 17.0.3 (21A360)/x"), "x");
    write(&xc.join("iOS DeviceSupport/iPhone14,2 16.4 (20E247)/x"), "x");
    write(&xc.join("watchOS DeviceSupport/Watch6,1 10.1 (21S71)/x"), "x");

    write(&lib.join("Developer/CoreSimulator/Caches/dyld/x"), "x");
    write(&xc.join("DocumentationCache/x"), "x");

    // archives: Runner has an old one, an older one and a new one; Solo has
    // only an old one, which is its newest and so is kept
    let archive = |day: &str, name: &str, app: &str, days_ago: u64| {
        write(
            &xc.join(format!("Archives/{day}/{name}.xcarchive/Info.plist")),
            &plist(&[("Name", &format!("<string>{app}</string>")), ("CreationDate", &date(days_ago))]),
        );
    };
    archive("2024-01-01", "Runner 1-1-24, 10.00", "Runner", 700);
    archive("2025-01-01", "Runner 1-1-25, 10.00", "Runner", 400);
    archive("2026-12-01", "Runner 12-1-26, 10.00", "Runner", 10);
    archive("2023-01-01", "Solo 1-1-23, 10.00", "Solo", 1000);

    let items = xcode::plan(&lib, Duration::from_secs(365 * DAY), false);
    let x = "Developer/Xcode";
    assert_eq!(names(&items, &lib), vec![
        ("simulator caches".into(), "Developer/CoreSimulator/Caches".into(), Some(Level::Light)),
        ("archives".into(), format!("{x}/Archives/2024-01-01/Runner 1-1-24, 10.00.xcarchive"), None),
        ("archives".into(), format!("{x}/Archives/2025-01-01/Runner 1-1-25, 10.00.xcarchive"), None),
        ("derived data".into(), format!("{x}/DerivedData/App-def"), Some(Level::Build)),
        ("derived data (orphaned)".into(), format!("{x}/DerivedData/Gone-abc"), Some(Level::Light)),
        ("derived data".into(), format!("{x}/DerivedData/ModuleCache.noindex"), Some(Level::Build)),
        ("documentation cache".into(), format!("{x}/DocumentationCache"), Some(Level::Build)),
        ("device support".into(), format!("{x}/iOS DeviceSupport/iPhone14,2 16.4 (20E247)"), Some(Level::Build)),
    ]);

    // a younger cutoff keeps more; the newest of each app is never a candidate
    let items = xcode::plan(&lib, Duration::from_secs(500 * DAY), false);
    let archived: Vec<_> = items.iter().filter(|i| i.level.is_none()).collect();
    assert_eq!(archived.len(), 1);

    // removing an archive removes its emptied day folder
    let old = items.iter().find(|i| i.level.is_none()).unwrap();
    xcode::remove(old).unwrap();
    assert!(!xc.join("Archives/2024-01-01").exists());
    assert!(xc.join("Archives/2026-12-01").exists());
}

#[test]
fn selection_by_level() {
    let item = |level| xcode::XItem {
        category: "x",
        path: "/x".into(),
        level,
        udid: None,
        size: 1,
    };
    assert!(item(Some(Level::Light)).selected(Level::Light, false));
    assert!(!item(Some(Level::Build)).selected(Level::Light, false));
    assert!(item(Some(Level::Build)).selected(Level::All, false));
    assert!(!item(None).selected(Level::All, false));
    assert!(item(None).selected(Level::Light, true));
}
