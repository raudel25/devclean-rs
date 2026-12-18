use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Args, Parser, Subcommand};

use devclean_rs::commands::{self, XcodeOptions};
use devclean_rs::fsutil;
use devclean_rs::level::Level;

const ABOUT: &str = "Reclaim disk space from developer projects and Xcode";

const LONG_ABOUT: &str = "\
Reclaim disk space from developer projects and Xcode.

Projects are found anywhere under the given directories by their marker files
(pubspec.yaml, package.json, Cargo.toml, *.csproj, pom.xml, build.gradle,
pyproject.toml, CMakeLists.txt, Package.swift, mix.exs, *.tex...). A path is
deleted only if git ignores it and tracks nothing inside it; projects outside
a git repository are reported but never touched.

Levels (each includes the previous one):

  light   caches; keeps incremental build state, so the next build stays fast
  build   build output (target, build, .next, bin, obj...); keeps dependencies
  all     dependencies (node_modules, Pods, .venv, vendor...)

'devclean toolchains' lists every toolchain with its markers and what each
level deletes. Lock files are never removed.";

#[derive(Parser)]
#[command(name = "devclean", version, about = ABOUT, long_about = LONG_ABOUT)]
struct Cli {
    #[command(subcommand)]
    command: Option<Cmd>,
}

#[derive(Subcommand)]
enum Cmd {
    /// Show what can be reclaimed, by repository and category (the default); never deletes
    Report {
        /// Directories to scan (default: the current one)
        paths: Vec<PathBuf>,
    },
    /// Caches only; keeps incremental build state, so the next build stays fast
    Light(CleanArgs),
    /// Build output too (target, build, .next, bin, obj...); keeps dependencies
    Build(CleanArgs),
    /// Dependencies too (node_modules, Pods, .venv...)
    All(CleanArgs),
    /// Remove every extra git worktree of each repository; branches are kept
    Worktrees {
        /// Directories to scan (default: the current one)
        paths: Vec<PathBuf>,
        /// Show what would be removed, delete nothing
        #[arg(short = 'n', long)]
        dry_run: bool,
        /// Also remove worktrees with uncommitted changes
        #[arg(short, long)]
        force: bool,
    },
    /// List the supported toolchains: their marker files and what each level deletes
    Toolchains,
    /// Xcode data in ~/Library (macOS): DerivedData, device support, simulators, archives
    #[command(long_about = XCODE_ABOUT)]
    Xcode(XcodeArgs),
}

const XCODE_ABOUT: &str = "\
Xcode data in ~/Library (macOS). Without a level, it only reports.

  light   orphaned DerivedData (its project no longer exists), simulator
          caches and logs, SwiftUI previews, device logs
  build   + all DerivedData, documentation cache, device support of older OS
          versions (the newest of each platform is kept), simulators whose
          runtime is no longer installed
  all     the same as build for now

Archives hold the dSYMs that symbolicate crash reports of released builds:
they are only deleted with --archives, only those older than --older-than,
and the newest archive of each app is always kept.";

#[derive(Args)]
struct CleanArgs {
    /// Directories to scan (default: the current one)
    paths: Vec<PathBuf>,
    /// Show what would be deleted, delete nothing
    #[arg(short = 'n', long)]
    dry_run: bool,
}

#[derive(Args)]
struct XcodeArgs {
    /// What to delete; without it, only report
    #[arg(value_enum)]
    level: Option<Level>,
    /// Show what would be deleted, delete nothing
    #[arg(short = 'n', long)]
    dry_run: bool,
    /// Also delete old archives
    #[arg(long)]
    archives: bool,
    /// Age in days from which archives can be deleted
    #[arg(long, value_name = "DAYS", default_value_t = 365)]
    older_than: u64,
}

/// Absolute paths of existing directories; the current one by default.
fn resolve(paths: Vec<PathBuf>) -> Result<Vec<PathBuf>, String> {
    let paths = if paths.is_empty() { vec![PathBuf::from(".")] } else { paths };
    paths
        .into_iter()
        .map(|p| match p.canonicalize() {
            Ok(abs) if abs.is_dir() => Ok(abs),
            Ok(_) => Err(format!("{} is not a directory", p.display())),
            Err(_) => Err(format!("{} does not exist", p.display())),
        })
        .collect()
}

fn run(cli: Cli) -> Result<(), String> {
    match cli.command.unwrap_or(Cmd::Report { paths: Vec::new() }) {
        Cmd::Report { paths } => commands::report(&resolve(paths)?),
        Cmd::Light(a) => commands::clean(&resolve(a.paths)?, Level::Light, a.dry_run),
        Cmd::Build(a) => commands::clean(&resolve(a.paths)?, Level::Build, a.dry_run),
        Cmd::All(a) => commands::clean(&resolve(a.paths)?, Level::All, a.dry_run),
        Cmd::Toolchains => commands::toolchains(),
        Cmd::Worktrees { paths, dry_run, force } => commands::worktrees(&resolve(paths)?, dry_run, force),
        Cmd::Xcode(a) => {
            if !cfg!(target_os = "macos") {
                return Err("Xcode data only exists on macOS".into());
            }
            let library = fsutil::home().ok_or("HOME is not set")?.join("Library");
            commands::xcode(&library, &XcodeOptions {
                level: a.level,
                dry: a.dry_run,
                archives: a.archives,
                older_than_days: a.older_than,
            });
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("devclean: {e}");
            ExitCode::from(2)
        }
    }
}
