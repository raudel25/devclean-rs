/// How much to delete. Each level includes the ones before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, clap::ValueEnum, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    /// Caches only; keeps incremental build state.
    Light,
    /// Build output too; keeps dependencies.
    Build,
    /// Dependencies too.
    All,
}

impl Level {
    pub fn name(self) -> &'static str {
        match self {
            Level::Light => "light",
            Level::Build => "build",
            Level::All => "all",
        }
    }
}
