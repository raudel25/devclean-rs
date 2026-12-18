//! What each toolchain regenerates, as data: the marker files that identify a
//! project and the paths (relative to the project) that each level deletes.
//!
//! Toolchains are TOML files, from three places, each overriding the one
//! before by name:
//! - built in: `toolchains/*.toml` of this repository, embedded by `build.rs`;
//! - the user's: `~/.config/devclean/toolchains/*.toml`, and `config.toml`
//!   there (`disable`, `[[toolchain]]`);
//! - a project's: `.devclean.toml` in any directory, for that tree.
//!
//! Rules from files are untrusted: `validate` refuses paths that leave the
//! project, match everything or match protected files, and every path still
//! has to pass the git rule before it is deleted.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::Deserialize;

use crate::level::Level;

/// `(file name, contents)` of every `toolchains/*.toml`.
const BUILTIN: &[(&str, &str)] = include!(concat!(env!("OUT_DIR"), "/builtin.rs"));

/// The JSON Schema of toolchain files, for editors (`#:schema` in their
/// first line). The file is `toolchain.schema.json` of this repository.
pub const SCHEMA_URL: &str = "https://raw.githubusercontent.com/raudel25/devclean-rs/main/toolchain.schema.json";

/// The name of a project's own toolchain file.
pub const PROJECT_FILE: &str = ".devclean.toml";

/// Names no rule may match, whoever wrote it: git's own files, secrets,
/// lock files and devclean's configuration.
const PROTECTED: &[&str] = &[
    ".git", ".gitignore", ".gitmodules", ".gitattributes", ".env", ".env.local", ".env.development",
    ".env.production", ".envrc", PROJECT_FILE, "Cargo.lock", "package-lock.json", "yarn.lock",
    "pnpm-lock.yaml", "bun.lockb", "bun.lock", "pubspec.lock", "poetry.lock", "Pipfile.lock",
    "uv.lock", "Gemfile.lock", "composer.lock", "go.sum", "mix.lock", "Podfile.lock", "flake.lock",
    "packages.lock.json", "gradle.lockfile", "Package.resolved",
];

/// A path relative to a project directory, deleted from `level` up.
///
/// The path is split on `/`; a segment may hold one `*` (`target/*/incremental`,
/// `*.egg-info`, `cmake-build-*`).
#[derive(Clone, Debug)]
pub struct Rule {
    pub level: Level,
    pub path: String,
    /// Dependencies are reported in their own category (`deps`).
    pub deps: bool,
    /// A file that must exist inside the path (`env` is only a virtualenv
    /// when it has a `pyvenv.cfg`).
    pub requires: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    Builtin,
    /// A file of the user's configuration directory.
    User(PathBuf),
    /// A `.devclean.toml`.
    Project(PathBuf),
}

#[derive(Clone, Debug)]
pub struct Toolchain {
    pub name: String,
    /// File names (`*.csproj`), or paths below the project
    /// (`ProjectSettings/ProjectVersion.txt`).
    pub markers: Vec<String>,
    pub rules: Vec<Rule>,
    /// Directory names that are caches wherever they are (`__pycache__`),
    /// deleted at level `light`.
    pub anywhere: Vec<String>,
    pub source: Source,
}

impl Toolchain {
    /// True when the scan must not descend into the child `name` of one of
    /// these projects: it is something the toolchain generates.
    pub fn generates(&self, name: &str) -> bool {
        self.rules.iter().any(|r| !r.path.contains('/') && glob(&r.path, name))
    }

    /// The category of its paths in reports: its name, and where it comes
    /// from unless it is built in.
    pub fn category(&self, deps: bool) -> String {
        match (&self.source, deps) {
            (Source::Builtin, false) => self.name.clone(),
            (Source::Builtin, true) => "deps".into(),
            (source, false) => format!("{} ({})", self.name, source.label()),
            (source, true) => format!("deps ({}, {})", self.name, source.label()),
        }
    }
}

impl Source {
    pub fn label(&self) -> &'static str {
        match self {
            Source::Builtin => "built in",
            Source::User(_) => "user",
            Source::Project(_) => "project",
        }
    }
}

/// `pattern` with at most one `*`.
pub fn glob(pattern: &str, name: &str) -> bool {
    match pattern.split_once('*') {
        None => pattern == name,
        Some((prefix, suffix)) => {
            name.len() >= prefix.len() + suffix.len() && name.starts_with(prefix) && name.ends_with(suffix)
        }
    }
}

// ── files ──────────────────────────────────────────────────────────────

/// One toolchain: a file of `toolchains/`, or a `[[toolchain]]` table.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Spec {
    name: String,
    markers: Vec<String>,
    #[serde(default)]
    light: Vec<RuleSpec>,
    #[serde(default)]
    build: Vec<RuleSpec>,
    #[serde(default)]
    deps: Vec<RuleSpec>,
    #[serde(default)]
    anywhere: Vec<String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum RuleSpec {
    Path(String),
    Detailed(DetailedRule),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DetailedRule {
    path: String,
    requires: Option<String>,
}

/// `config.toml` and `.devclean.toml`: toolchains to turn off and to add.
#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct ConfigSpec {
    #[serde(default)]
    disable: Vec<String>,
    #[serde(default)]
    toolchain: Vec<Spec>,
}

/// The contents of a configuration file.
#[derive(Debug, Default)]
pub struct Config {
    pub disable: Vec<String>,
    pub toolchains: Vec<Toolchain>,
}

fn source_name(source: &Source) -> String {
    match source {
        Source::Builtin => "built-in toolchain".into(),
        Source::User(p) | Source::Project(p) => p.display().to_string(),
    }
}

/// A file with a single toolchain (`toolchains/*.toml`).
pub fn parse_toolchain(text: &str, source: Source) -> Result<Toolchain, String> {
    let spec: Spec =
        toml::from_str(text).map_err(|e| format!("{}: {}", source_name(&source), e.message()))?;
    Toolchain::from_spec(spec, source.clone()).map_err(|e| format!("{}: {e}", source_name(&source)))
}

/// A configuration file (`config.toml`, `.devclean.toml`).
pub fn parse_config(text: &str, source: Source) -> Result<Config, String> {
    let spec: ConfigSpec =
        toml::from_str(text).map_err(|e| format!("{}: {}", source_name(&source), e.message()))?;
    let toolchains = spec
        .toolchain
        .into_iter()
        .map(|t| Toolchain::from_spec(t, source.clone()))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("{}: {e}", source_name(&source)))?;
    Ok(Config { disable: spec.disable, toolchains })
}

/// Either kind of file: a configuration when it has `disable` or
/// `[[toolchain]]`, else a single toolchain.
pub fn parse_any(text: &str, source: Source) -> Result<Config, String> {
    let table: toml::Table =
        toml::from_str(text).map_err(|e| format!("{}: {}", source_name(&source), e.message()))?;
    if table.contains_key("toolchain") || table.contains_key("disable") {
        parse_config(text, source)
    } else {
        Ok(Config { disable: Vec::new(), toolchains: vec![parse_toolchain(text, source)?] })
    }
}

impl Toolchain {
    fn from_spec(spec: Spec, source: Source) -> Result<Toolchain, String> {
        let mut rules = Vec::new();
        for (level, deps, list) in
            [(Level::Light, false, spec.light), (Level::Build, false, spec.build), (Level::All, true, spec.deps)]
        {
            for rule in list {
                let (path, requires) = match rule {
                    RuleSpec::Path(path) => (path, None),
                    RuleSpec::Detailed(d) => (d.path, d.requires),
                };
                rules.push(Rule { level, path, deps, requires });
            }
        }
        let toolchain =
            Toolchain { name: spec.name, markers: spec.markers, rules, anywhere: spec.anywhere, source };
        toolchain.validate()?;
        Ok(toolchain)
    }

    /// Refuses rules that could delete what is not regenerable: paths that
    /// leave the project or match every name, protected files, or the
    /// toolchain's own markers.
    pub fn validate(&self) -> Result<(), String> {
        let name = &self.name;
        if name.is_empty() || !name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_') {
            return Err(format!("Toolchain name {name:?} must be lowercase letters, digits, - or _"));
        }
        if self.markers.is_empty() {
            return Err(format!("Toolchain {name} has no markers"));
        }
        for marker in &self.markers {
            check_pattern(marker).map_err(|e| format!("Marker {marker} of toolchain {name} {e}"))?;
        }
        // a marker such as *.tex stands for some x.tex
        let samples: Vec<String> =
            self.markers.iter().map(|m| m.rsplit('/').next().unwrap_or(m).replace('*', "x")).collect();
        for rule in &self.rules {
            let path = &rule.path;
            check_pattern(path).map_err(|e| format!("Rule {path} of toolchain {name} {e}"))?;
            let last = path.rsplit('/').next().unwrap_or(path);
            if let Some(p) = PROTECTED.iter().find(|p| glob(last, p)) {
                return Err(format!("Rule {path} of toolchain {name} would match {p}, which is never deleted"));
            }
            if !path.contains('/') {
                if let Some(m) = samples.iter().find(|m| glob(path, m)) {
                    return Err(format!("Rule {path} of toolchain {name} would match its marker {m}"));
                }
            }
            if let Some(req) = &rule.requires {
                check_pattern(req).map_err(|e| format!("Requirement {req} of toolchain {name} {e}"))?;
            }
        }
        for dir in &self.anywhere {
            if dir.contains('/') || dir.contains('*') || dir.is_empty() || dir == "." || dir == ".." {
                return Err(format!("Anywhere directory {dir} of toolchain {name} must be a plain directory name"));
            }
            if PROTECTED.contains(&dir.as_str()) {
                return Err(format!("Anywhere directory {dir} of toolchain {name} is never deleted"));
            }
        }
        Ok(())
    }
}

/// A relative path whose segments are names or single-`*` patterns; a bare
/// `*` only goes before a name (`target/*/incremental`), never last.
fn check_pattern(pattern: &str) -> Result<(), &'static str> {
    if pattern.is_empty() {
        return Err("is empty");
    }
    if pattern.starts_with('/') || pattern.starts_with('~') {
        return Err("must be relative to the project");
    }
    for segment in pattern.split('/') {
        if segment.is_empty() || segment == "." || segment == ".." {
            return Err("has an empty, . or .. segment");
        }
        if segment.matches('*').count() > 1 {
            return Err("has more than one * in a segment");
        }
    }
    if pattern.rsplit('/').next() == Some("*") {
        return Err("matches every name");
    }
    Ok(())
}

// ── registry ───────────────────────────────────────────────────────────

/// The toolchains in effect.
#[derive(Clone, Debug, Default)]
pub struct Registry {
    pub toolchains: Vec<Arc<Toolchain>>,
}

impl Registry {
    /// The toolchains embedded in the binary.
    pub fn builtin() -> Registry {
        let toolchains = BUILTIN
            .iter()
            .map(|(file, text)| {
                parse_toolchain(text, Source::Builtin)
                    .unwrap_or_else(|e| panic!("toolchains/{file} is invalid: {e}"))
            })
            .map(Arc::new)
            .collect();
        Registry { toolchains }
    }

    /// The built-in toolchains with the user's configuration on top.
    pub fn load() -> Result<Registry, String> {
        let mut registry = Registry::builtin();
        if let Some(dir) = user_config_dir() {
            registry.load_user(&dir)?;
        }
        Ok(registry)
    }

    /// `dir/config.toml`, then every `dir/toolchains/*.toml`.
    pub fn load_user(&mut self, dir: &Path) -> Result<(), String> {
        let config_file = dir.join("config.toml");
        if config_file.is_file() {
            let text = read(&config_file)?;
            self.apply(parse_config(&text, Source::User(config_file))?);
        }
        for file in crate::fsutil::children(&dir.join("toolchains")) {
            if file.extension().is_some_and(|e| e == "toml") {
                let text = read(&file)?;
                let toolchain = parse_toolchain(&text, Source::User(file))?;
                self.apply(Config { disable: Vec::new(), toolchains: vec![toolchain] });
            }
        }
        Ok(())
    }

    /// Turns off the disabled toolchains, then adds the new ones; one with
    /// the name of an existing toolchain replaces it.
    pub fn apply(&mut self, config: Config) {
        self.toolchains.retain(|t| !config.disable.contains(&t.name));
        for toolchain in config.toolchains {
            self.toolchains.retain(|t| t.name != toolchain.name);
            self.toolchains.push(Arc::new(toolchain));
        }
    }

    pub fn find(&self, name: &str) -> Option<&Arc<Toolchain>> {
        self.toolchains.iter().find(|t| t.name == name)
    }

    /// The toolchain whose `anywhere` list has the directory `name`.
    pub fn anywhere(&self, name: &str) -> Option<&Arc<Toolchain>> {
        self.toolchains.iter().find(|t| t.anywhere.iter().any(|a| a == name))
    }

    /// This registry with a `.devclean.toml` applied.
    pub fn with_project_file(&self, file: &Path) -> Result<Registry, String> {
        let config = parse_config(&read(file)?, Source::Project(file.to_path_buf()))?;
        let mut registry = self.clone();
        registry.apply(config);
        Ok(registry)
    }
}

/// A toolchain given on the command line (`devclean toolchains new`).
#[derive(Debug, Default)]
pub struct ToolchainSpec {
    pub name: String,
    pub markers: Vec<String>,
    pub light: Vec<String>,
    pub build: Vec<String>,
    pub deps: Vec<String>,
}

impl ToolchainSpec {
    /// The TOML file for it, validated.
    pub fn to_toml(&self) -> Result<String, String> {
        let quoted = |v: &[String]| {
            let items: Vec<String> = v.iter().map(|s| toml::Value::String(s.clone()).to_string()).collect();
            format!("[{}]", items.join(", "))
        };
        let mut text = format!(
            "#:schema {SCHEMA_URL}\n# Created with `devclean toolchains new`. See `devclean toolchains --help`.\nname = {}\nmarkers = {}\n",
            toml::Value::String(self.name.clone()),
            quoted(&self.markers)
        );
        for (key, list) in [("light", &self.light), ("build", &self.build), ("deps", &self.deps)] {
            if !list.is_empty() {
                text += &format!("{key} = {}\n", quoted(list));
            }
        }
        let toolchain = parse_toolchain(&text, Source::Builtin)?;
        if toolchain.rules.is_empty() {
            return Err(format!("Toolchain {} has no paths: give --light, --build or --deps", self.name));
        }
        Ok(text)
    }
}

/// Where the user's toolchain `name` lives.
pub fn user_toolchain_file(config_dir: &Path, name: &str) -> PathBuf {
    config_dir.join("toolchains").join(format!("{name}.toml"))
}

fn read(file: &Path) -> Result<String, String> {
    std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))
}

/// `$XDG_CONFIG_HOME/devclean`, or `~/.config/devclean` (also on macOS).
pub fn user_config_dir() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| crate::fsutil::home().map(|h| h.join(".config")))?;
    Some(base.join("devclean"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn toolchain(text: &str) -> Result<Toolchain, String> {
        parse_toolchain(text, Source::Builtin)
    }

    #[test]
    fn globs() {
        assert!(glob("target", "target"));
        assert!(glob("*.egg-info", "pkg.egg-info"));
        assert!(glob("cmake-build-*", "cmake-build-debug"));
        assert!(glob("_minted*", "_minted-main"));
        assert!(!glob("*.aux", "aux"));
        assert!(!glob("target", "targets"));
    }

    #[test]
    fn every_builtin_is_valid_and_unique() {
        let registry = Registry::builtin();
        assert_eq!(registry.toolchains.len(), BUILTIN.len());
        for (i, t) in registry.toolchains.iter().enumerate() {
            assert!(registry.toolchains[..i].iter().all(|o| o.name != t.name), "{} twice", t.name);
            assert_eq!(format!("{}.toml", t.name), BUILTIN[i].0, "the file is named after the toolchain");
        }
    }

    #[test]
    fn rule_forms() {
        let t = toolchain(
            r#"name = "x"
markers = ["x.json"]
light = ["cache"]
build = ["out", "*.o"]
deps = [{ path = "env", requires = "pyvenv.cfg" }]"#,
        )
        .unwrap();
        let rules: Vec<_> = t.rules.iter().map(|r| (r.level, r.path.as_str(), r.deps, r.requires.as_deref())).collect();
        assert_eq!(rules, vec![
            (Level::Light, "cache", false, None),
            (Level::Build, "out", false, None),
            (Level::Build, "*.o", false, None),
            (Level::All, "env", true, Some("pyvenv.cfg")),
        ]);
    }

    fn refused(rule: &str) -> String {
        toolchain(&format!("name = \"x\"\nmarkers = [\"x.cfg\", \"*.tex\"]\nbuild = [\"{rule}\"]")).unwrap_err()
    }

    #[test]
    fn dangerous_rules_are_refused() {
        let at = "built-in toolchain: ";
        assert_eq!(refused("*"), format!("{at}Rule * of toolchain x matches every name"));
        assert_eq!(refused("../up"), format!("{at}Rule ../up of toolchain x has an empty, . or .. segment"));
        assert_eq!(refused("/etc"), format!("{at}Rule /etc of toolchain x must be relative to the project"));
        assert_eq!(refused("~/x"), format!("{at}Rule ~/x of toolchain x must be relative to the project"));
        assert_eq!(refused("a//b"), format!("{at}Rule a//b of toolchain x has an empty, . or .. segment"));
        assert_eq!(refused("*.*"), format!("{at}Rule *.* of toolchain x has more than one * in a segment"));
        assert_eq!(refused(".env*"), format!("{at}Rule .env* of toolchain x would match .env, which is never deleted"));
        assert_eq!(refused("*.lock"), format!("{at}Rule *.lock of toolchain x would match Cargo.lock, which is never deleted"));
        assert_eq!(refused(".gi*"), format!("{at}Rule .gi* of toolchain x would match .git, which is never deleted"));
        assert_eq!(refused("*.cfg"), format!("{at}Rule *.cfg of toolchain x would match its marker x.cfg"));
        assert_eq!(refused("cache/*"), format!("{at}Rule cache/* of toolchain x matches every name"));
        assert_eq!(refused("*.tex"), format!("{at}Rule *.tex of toolchain x would match its marker x.tex"));
        assert!(refused("src/*.lock").contains("never deleted"));
    }

    #[test]
    fn bad_files_are_refused() {
        assert!(toolchain("name = \"X Y\"\nmarkers = [\"a\"]").unwrap_err().contains("must be lowercase"));
        assert!(toolchain("name = \"x\"\nmarkers = []").unwrap_err().contains("has no markers"));
        assert!(toolchain("name = \"x\"\nmarkers = [\"a\"]\nbiuld = [\"b\"]").unwrap_err().contains("unknown field"));
        assert!(toolchain("name = \"x\"\nmarkers = [\"a\"]\nanywhere = [\"a/b\"]").unwrap_err().contains("plain directory"));
    }

    #[test]
    fn configs_disable_and_replace() {
        let mut registry = Registry::builtin();
        let config = parse_config(
            r#"disable = ["latex"]
[[toolchain]]
name = "rust"
markers = ["Cargo.toml"]
build = ["target", "out"]"#,
            Source::Project(".devclean.toml".into()),
        )
        .unwrap();
        registry.apply(config);
        assert!(registry.find("latex").is_none());
        let rust = registry.find("rust").unwrap();
        assert_eq!(rust.rules.len(), 2);
        assert_eq!(rust.category(false), "rust (project)");
        assert_eq!(rust.category(true), "deps (rust, project)");
    }

    /// The schema describes the same fields as `Spec`, and every built-in
    /// file points to it and uses only those fields.
    #[test]
    fn the_schema_matches_the_files() {
        let schema: serde_json::Value = serde_json::from_str(include_str!("../toolchain.schema.json")).unwrap();
        assert_eq!(schema["$id"], SCHEMA_URL);
        let mut fields: Vec<&str> = schema["properties"].as_object().unwrap().keys().map(String::as_str).collect();
        fields.sort();
        assert_eq!(fields, ["anywhere", "build", "deps", "light", "markers", "name"]);
        for (file, text) in BUILTIN {
            assert_eq!(text.lines().next(), Some(format!("#:schema {SCHEMA_URL}").as_str()), "{file}");
            let table: toml::Table = toml::from_str(text).unwrap();
            for key in table.keys() {
                assert!(fields.contains(&key.as_str()), "{file}: {key} is not in the schema");
            }
        }
    }

    #[test]
    fn specs_become_valid_files() {
        let spec = ToolchainSpec {
            name: "dart-frog".into(),
            markers: vec!["dart_frog.yaml".into()],
            build: vec![".dart_frog".into(), "a \"quoted\" dir".into()],
            ..Default::default()
        };
        let t = toolchain(&spec.to_toml().unwrap()).unwrap();
        assert_eq!(t.rules[1].path, "a \"quoted\" dir");
        let empty = ToolchainSpec { name: "x".into(), markers: vec!["x".into()], ..Default::default() };
        assert_eq!(empty.to_toml().unwrap_err(), "Toolchain x has no paths: give --light, --build or --deps");
        let bad = ToolchainSpec { build: vec!["*".into()], ..empty };
        assert!(bad.to_toml().unwrap_err().contains("matches every name"));
    }
}
