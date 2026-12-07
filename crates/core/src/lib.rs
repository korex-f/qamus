//! qamus-core: lookup, cache and normalization for the qamus dictionary.
//!
//! Front-ends (CLI, TUI, GTK, Walker) talk only to [`Dictionary`]; no lookup
//! logic lives in UI code. See CLAUDE.md for the architecture.
//!

pub mod bidi;
pub mod cache;
pub mod html;
pub mod model;
pub mod normalize;
pub mod paths;
pub mod source;

pub use cache::{Cache, Stats, Ttl};
pub use model::*;
pub use source::{Source, SourceError, SourceKind, WiktionarySource};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Source(#[from] SourceError),
    #[error("cache database error: {0}")]
    Cache(#[from] rusqlite::Error),
    #[error("cache I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("cache schema version {found} is newer than this qamus supports ({supported}); upgrade qamus or delete the cache file")]
    SchemaTooNew { found: u32, supported: u32 },
    #[error("cannot locate a cache directory: neither XDG_CACHE_HOME nor HOME is set")]
    NoCacheDir,
}
