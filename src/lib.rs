//! devclean: reclaims disk space from developer projects and Xcode.
//!
//! Projects are found by their marker files (`scan`), each toolchain says what
//! it regenerates (`toolchains`, a table that `projects` reads), and a path is only deleted when git ignores it
//! and tracks nothing inside it (`git`). Xcode data has no git, so `xcode`
//! has its own rules.

#[cfg(not(unix))]
compile_error!("devclean supports macOS and Linux only");

pub mod clean;
pub mod commands;
pub mod fsutil;
pub mod git;
pub mod level;
pub mod projects;
pub mod scan;
pub mod toolchains;
#[cfg(feature = "tui")]
pub mod tui;
pub mod xcode;
