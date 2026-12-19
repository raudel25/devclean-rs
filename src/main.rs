use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Args, Parser, Subcommand};

use devclean_rs::commands::{self, XcodeOptions};
use devclean_rs::fsutil;
use devclean_rs::level::Level;
use devclean_rs::toolchains::{self, Registry, ToolchainSpec};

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
level deletes; you can add your own (see 'devclean toolchains --help').
'devclean -i' lets you choose what to delete in an interactive interface.
Lock files are never removed.";

#[derive(Parser)]
#[command(name = "devclean", version, about = ABOUT, long_about = LONG_ABOUT, args_conflicts_with_subcommands = true)]
struct Cli {
    /// Choose what to delete in an interactive interface
    #[arg(short, long)]
    interactive: bool,
    /// With -i: the level to start at (1, 2 and 3 change it)
    #[arg(long, value_enum, requires = "interactive", default_value = "build")]
    level: Level,
    /// With -i: delete nothing, only show what would be freed
    #[arg(short = 'n', long, requires = "interactive")]
    dry_run: bool,
    /// With -i: directories to scan (default: the current one)
    #[arg(requires = "interactive")]
    paths: Vec<PathBuf>,
    #[command(subcommand)]
    command: Option<Cmd>,
}

#[derive(Subcommand)]
enum Cmd {
    /// Show what can be reclaimed, by repository and category (the default); never deletes
    Report {
        /// Directories to scan (default: the current one)
        paths: Vec<PathBuf>,
        /// Print JSON instead of text
        #[arg(long)]
        json: bool,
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
        /// Print JSON instead of text
        #[arg(long)]
        json: bool,
    },
    /// List the toolchains (built in and yours): their marker files and what each level deletes
    #[command(long_about = TOOLCHAINS_ABOUT)]
    Toolchains {
        /// Print JSON instead of text
        #[arg(long)]
        json: bool,
        #[command(subcommand)]
        action: Option<ToolchainCmd>,
    },
    /// Xcode data in ~/Library (macOS): DerivedData, device support, simulators, archives
    #[command(long_about = XCODE_ABOUT)]
    Xcode(XcodeArgs),
}

const TOOLCHAINS_ABOUT: &str = "\
List the toolchains in effect: their marker files and what each level deletes.

Toolchains are TOML files. Besides the built-in ones, devclean reads:

  ~/.config/devclean/toolchains/*.toml   one toolchain per file
  ~/.config/devclean/config.toml         disable = [\"latex\"], [[toolchain]] tables
  .devclean.toml                         in any directory, for that tree

($XDG_CONFIG_HOME replaces ~/.config.) A toolchain with the name of another
replaces it. A toolchain file looks like:

  name = \"dart-frog\"
  markers = [\"dart_frog.yaml\"]          # or \"*.ext\", or \"sub/file\"
  light = [\".dart_frog/cache\"]          # caches
  build = [\"build\", \"*.o\"]             # build output
  deps = [{ path = \"env\", requires = \"pyvenv.cfg\" }]   # dependencies
  anywhere = [\"__pycache__\"]            # cache folders found anywhere

Rules are refused if they leave the project, match every name, or match git
files, .env files, lock files or the toolchain's markers; and every path must
still be ignored by git and hold nothing tracked.

  devclean toolchains new dart-frog --marker dart_frog.yaml --build .dart_frog
  devclean toolchains add file.toml        # validate and install a file
  devclean toolchains remove dart-frog
  devclean toolchains check file.toml --on some/project   # try it: a dry run";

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

#[derive(Subcommand)]
enum ToolchainCmd {
    /// List the toolchains in effect (the default)
    List,
    /// Create a toolchain in your configuration from the command line
    New {
        /// Its name: lowercase letters, digits, - or _
        name: String,
        /// A file that marks a project: a name, "*.ext" or "sub/file" (repeatable)
        #[arg(long = "marker", value_name = "FILE", required = true)]
        markers: Vec<String>,
        /// A cache path, deleted at level light (repeatable)
        #[arg(long, value_name = "PATH")]
        light: Vec<String>,
        /// A build output path, deleted at level build (repeatable)
        #[arg(long, value_name = "PATH")]
        build: Vec<String>,
        /// A dependency path, deleted at level all (repeatable)
        #[arg(long, value_name = "PATH")]
        deps: Vec<String>,
        /// Replace a toolchain of yours with the same name
        #[arg(short, long)]
        force: bool,
    },
    /// Validate a toolchain file and install it in your configuration
    Add {
        /// The toolchain file (.toml)
        file: PathBuf,
        /// Replace a toolchain of yours with the same name
        #[arg(short, long)]
        force: bool,
    },
    /// Remove a toolchain of yours (built-in ones can be disabled in config.toml)
    Remove {
        name: String,
    },
    /// Validate a toolchain file (or a config / .devclean.toml) and print it
    Check {
        file: PathBuf,
        /// Also show what its rules would delete in this directory (a dry run)
        #[arg(long, value_name = "DIR")]
        on: Option<PathBuf>,
    },
}

#[derive(Args)]
struct CleanArgs {
    /// Directories to scan (default: the current one)
    paths: Vec<PathBuf>,
    /// Show what would be deleted, delete nothing
    #[arg(short = 'n', long)]
    dry_run: bool,
    /// Print JSON instead of text
    #[arg(long)]
    json: bool,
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
    /// Print JSON instead of text
    #[arg(long)]
    json: bool,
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
    if cli.interactive {
        return interactive(resolve(cli.paths)?, cli.level, cli.dry_run);
    }
    let command = cli.command.unwrap_or(Cmd::Report { paths: Vec::new(), json: false });
    if let Cmd::Toolchains { action: Some(action), json } = command {
        return toolchain_command(action, json);
    }
    let registry = Registry::load()?;
    match command {
        Cmd::Report { paths, json } => commands::report(&resolve(paths)?, &registry, json),
        Cmd::Light(a) => commands::clean(&resolve(a.paths)?, Level::Light, a.dry_run, &registry, a.json),
        Cmd::Build(a) => commands::clean(&resolve(a.paths)?, Level::Build, a.dry_run, &registry, a.json),
        Cmd::All(a) => commands::clean(&resolve(a.paths)?, Level::All, a.dry_run, &registry, a.json),
        Cmd::Toolchains { json, .. } => commands::toolchains(&registry, json),
        Cmd::Worktrees { paths, dry_run, force, json } => {
            commands::worktrees(&resolve(paths)?, dry_run, force, &registry, json)
        }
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
                json: a.json,
            });
        }
    }
    Ok(())
}

#[cfg(feature = "tui")]
fn interactive(roots: Vec<PathBuf>, level: Level, dry: bool) -> Result<(), String> {
    let summary = devclean_rs::tui::run(roots, Registry::load()?, level, dry)?;
    for w in &summary.warnings {
        eprintln!("devclean: ignoring {w}");
    }
    if summary.freed > 0 {
        let verb = if summary.dry { "Would free" } else { "Freed" };
        println!("{verb} {}.", fsutil::human(summary.freed));
    }
    Ok(())
}

#[cfg(not(feature = "tui"))]
fn interactive(_: Vec<PathBuf>, _: Level, _: bool) -> Result<(), String> {
    Err("This devclean was built without the interactive interface (the tui feature)".into())
}

fn toolchain_command(action: ToolchainCmd, json: bool) -> Result<(), String> {
    let config_dir = || toolchains::user_config_dir().ok_or_else(|| "HOME is not set".to_string());
    match action {
        ToolchainCmd::List => commands::toolchains(&Registry::load()?, json),
        ToolchainCmd::New { name, markers, light, build, deps, force } => {
            let spec = ToolchainSpec { name, markers, light, build, deps };
            commands::new_toolchain(&config_dir()?, &spec, force)?
        }
        ToolchainCmd::Add { file, force } => commands::add_toolchain(&config_dir()?, &file, force)?,
        ToolchainCmd::Remove { name } => commands::remove_toolchain(&config_dir()?, &name)?,
        ToolchainCmd::Check { file, on } => {
            let on = on.map(|d| resolve(vec![d])).transpose()?;
            commands::check_toolchains(&file, on.as_ref().map(|d| d[0].as_path()))?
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
