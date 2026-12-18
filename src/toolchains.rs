//! What each toolchain regenerates, as data: the marker files that identify a
//! project and the paths (relative to the project) that each level deletes.
//! The scan, the plan and `devclean toolchains` all read this table.

use crate::level::Level;

/// A path relative to a project directory, deleted from `level` up.
///
/// The path is split on `/`; a segment may hold one `*` (`target/*/incremental`,
/// `*.egg-info`, `cmake-build-*`).
#[derive(Debug)]
pub struct Rule {
    pub level: Level,
    pub path: &'static str,
    /// Dependencies are reported in their own category (`deps`).
    pub deps: bool,
    /// A file that must exist inside the path (`env` is only a virtualenv
    /// when it has a `pyvenv.cfg`).
    pub requires: Option<&'static str>,
}

const fn light(path: &'static str) -> Rule {
    Rule { level: Level::Light, path, deps: false, requires: None }
}

const fn build(path: &'static str) -> Rule {
    Rule { level: Level::Build, path, deps: false, requires: None }
}

const fn deps(path: &'static str) -> Rule {
    Rule { level: Level::All, path, deps: true, requires: None }
}

#[derive(Debug)]
pub struct Toolchain {
    pub name: &'static str,
    /// File names (`*.csproj`), or paths below the project
    /// (`ProjectSettings/ProjectVersion.txt`).
    pub markers: &'static [&'static str],
    pub rules: &'static [Rule],
}

impl Toolchain {
    /// True when the scan must not descend into the child `name` of one of
    /// these projects: it is something the toolchain generates.
    pub fn generates(&self, name: &str) -> bool {
        self.rules.iter().any(|r| !r.path.contains('/') && glob(r.path, name))
    }
}

/// Directories that are caches wherever they are, with their toolchain.
pub const ANYWHERE: &[(&str, &str)] = &[("__pycache__", "python"), (".ipynb_checkpoints", "python")];

/// `pattern` with at most one `*`.
pub fn glob(pattern: &str, name: &str) -> bool {
    match pattern.split_once('*') {
        None => pattern == name,
        Some((prefix, suffix)) => {
            name.len() >= prefix.len() + suffix.len() && name.starts_with(prefix) && name.ends_with(suffix)
        }
    }
}

pub fn find(name: &str) -> Option<&'static Toolchain> {
    TOOLCHAINS.iter().find(|t| t.name == name)
}

pub static TOOLCHAINS: &[Toolchain] = &[
    Toolchain {
        name: "flutter",
        markers: &["pubspec.yaml"],
        rules: &[
            light("build/app/outputs"),
            light("build/test_cache"),
            build("build"),
            build(".dart_tool"),
            deps("ios/Pods"),
            deps("ios/.symlinks"),
            deps("macos/Pods"),
            deps("android/.gradle"),
            deps("android/.cxx"),
            deps("android/app/build"),
            deps(".flutter-plugins-dependencies"),
        ],
    },
    Toolchain {
        name: "node",
        markers: &["package.json"],
        rules: &[
            light(".next/cache"),
            light(".next/dev"),
            light(".turbo/cache"),
            light(".parcel-cache"),
            light(".angular/cache"),
            light(".eslintcache"),
            light("node_modules/.cache"),
            light("node_modules/.vite"),
            build(".next"),
            build(".nuxt"),
            build(".output"),
            build(".svelte-kit"),
            build(".astro"),
            build(".docusaurus"),
            build(".turbo"),
            build("dist"),
            build("build"),
            build("out"),
            build("coverage"),
            build("storybook-static"),
            build("*.tsbuildinfo"),
            deps("node_modules"),
            deps(".yarn/cache"),
            deps(".pnpm-store"),
        ],
    },
    Toolchain {
        name: "rust",
        // only workspace roots and standalone crates have a target/
        markers: &["Cargo.toml"],
        rules: &[light("target/*/incremental"), light("target/*/*/incremental"), build("target")],
    },
    Toolchain {
        name: "dotnet",
        markers: &["*.csproj", "*.fsproj", "*.vbproj"],
        rules: &[light("TestResults"), build("bin"), build("obj")],
    },
    Toolchain {
        name: "python",
        markers: &["pyproject.toml", "requirements.txt", "setup.py", "setup.cfg", "Pipfile", "tox.ini"],
        rules: &[
            light(".pytest_cache"),
            light(".mypy_cache"),
            light(".ruff_cache"),
            light(".pytype"),
            light(".pyre"),
            light(".hypothesis"),
            light("htmlcov"),
            light(".coverage"),
            build("build"),
            build("dist"),
            build(".eggs"),
            build("*.egg-info"),
            build(".tox"),
            build(".nox"),
            deps(".venv"),
            deps("venv"),
            Rule { level: Level::All, path: "env", deps: true, requires: Some("pyvenv.cfg") },
        ],
    },
    Toolchain {
        name: "maven",
        markers: &["pom.xml"],
        rules: &[build("target")],
    },
    Toolchain {
        name: "gradle",
        markers: &["build.gradle", "build.gradle.kts", "settings.gradle", "settings.gradle.kts"],
        rules: &[
            light("build/tmp"),
            light("build/reports"),
            light("build/test-results"),
            build("build"),
            build(".gradle"),
            build(".kotlin"),
            build(".cxx"),
        ],
    },
    Toolchain {
        name: "scala",
        markers: &["build.sbt"],
        rules: &[build("target"), build("project/target"), build("project/project"), build(".bloop"), build(".metals")],
    },
    Toolchain {
        name: "cmake",
        markers: &["CMakeLists.txt"],
        rules: &[build("build"), build("cmake-build-*"), build("out")],
    },
    Toolchain {
        name: "swift",
        markers: &["Package.swift"],
        rules: &[build(".build")],
    },
    Toolchain {
        name: "cocoapods",
        markers: &["Podfile"],
        rules: &[deps("Pods")],
    },
    Toolchain {
        name: "elixir",
        markers: &["mix.exs"],
        rules: &[light(".elixir_ls"), build("_build"), deps("deps")],
    },
    Toolchain {
        name: "haskell",
        markers: &["stack.yaml", "cabal.project", "*.cabal"],
        rules: &[build(".stack-work"), build("dist-newstyle")],
    },
    Toolchain {
        name: "zig",
        markers: &["build.zig"],
        rules: &[build("zig-cache"), build(".zig-cache"), build("zig-out")],
    },
    Toolchain {
        name: "php",
        markers: &["composer.json"],
        rules: &[deps("vendor")],
    },
    Toolchain {
        name: "ruby",
        markers: &["Gemfile"],
        rules: &[light("tmp/cache"), deps("vendor/bundle")],
    },
    Toolchain {
        name: "unity",
        markers: &["ProjectSettings/ProjectVersion.txt"],
        rules: &[light("Logs"), light("Temp"), build("Library"), build("obj")],
    },
    Toolchain {
        name: "godot",
        markers: &["project.godot"],
        rules: &[build(".godot"), build(".import")],
    },
    Toolchain {
        name: "latex",
        // auxiliary files; the PDFs are kept
        markers: &["*.tex"],
        rules: &[
            light("*.aux"),
            light("*.log"),
            light("*.bcf"),
            light("*.blg"),
            light("*.fls"),
            light("*.fdb_latexmk"),
            light("*.out"),
            light("*.run.xml"),
            light("*.synctex.gz"),
            light("*.toc"),
            light("*.lof"),
            light("*.lot"),
            light("*.nav"),
            light("*.snm"),
            light("*.xdv"),
            light("*.bbl"),
            light("*-blx.bib"),
            light("_minted*"),
        ],
    },
];

#[cfg(test)]
mod tests {
    use super::*;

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
    fn names_are_unique_and_patterns_have_one_star() {
        for (i, t) in TOOLCHAINS.iter().enumerate() {
            assert!(TOOLCHAINS[..i].iter().all(|o| o.name != t.name), "{} twice", t.name);
            for r in t.rules {
                assert!(r.path.split('/').all(|s| s.matches('*').count() <= 1), "{}", r.path);
                assert!(!r.path.ends_with(".lock"), "lock files are never removed");
            }
        }
    }

    #[test]
    fn dot_env_files_are_never_rules() {
        // `.env` holds secrets; virtualenvs are `.venv`, `venv` or `env` with a pyvenv.cfg
        for t in TOOLCHAINS {
            assert!(t.rules.iter().all(|r| r.path != ".env"));
        }
    }
}
