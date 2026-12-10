//! qamus-core: lookup, cache and normalization for the qamus dictionary.
//!
//! Front-ends (CLI, TUI, GTK, Walker) talk only to [`Dictionary`]; no lookup
//! logic lives in UI code. See AGENTS.md for the architecture.
//!
//! ```no_run
//! use qamus_core::{Cache, Dictionary, LookupOptions, WiktionarySource, default_langs};
//!
//! let source = WiktionarySource::new(default_langs());
//! let mut dict = Dictionary::new(Cache::open_default()?, vec![Box::new(source)]);
//! if let Some(result) = dict.lookup("élève", &LookupOptions::default())? {
//!     println!("{}", serde_json::to_string_pretty(&result).unwrap());
//! }
//! # Ok::<(), qamus_core::Error>(())
//! ```

pub mod audio;
pub mod cache;
pub mod dictionary;
pub mod entry;
pub mod history;
pub mod html;
pub mod install;
pub mod labels;
pub mod model;
pub mod normalize;
pub mod pack;
pub mod paths;
pub mod source;

pub use cache::{Cache, Stats, Ttl};
pub use dictionary::{Dictionary, LookupOptions, candidates};
pub use entry::*;
pub use install::{
    InstallSource, InstalledPack, MANIFEST_URL, Phase, Progress, install, list, remove,
};
pub use model::*;
pub use pack::{Hit, LanguageInfo, PACK_SCHEMA_SQL, PACK_SCHEMA_VERSION, Pack, known_langs};
pub use source::{Source, SourceError, SourceKind, WiktionarySource};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Source(#[from] SourceError),
    #[error("database error: {0}")]
    Cache(#[from] rusqlite::Error),
    #[error("cache holds malformed data: {0}")]
    CacheData(#[from] serde_json::Error),
    #[error("cache I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error(
        "cache schema version {found} is newer than this qamus supports ({supported}); upgrade qamus or delete the cache file"
    )]
    SchemaTooNew { found: u32, supported: u32 },
    #[error("cannot locate a cache directory: neither XDG_CACHE_HOME nor HOME is set")]
    NoCacheDir,
    #[error(
        "pack schema {found} is not supported by this qamus (expected {supported}); update qamus"
    )]
    PackSchema { found: u32, supported: u32 },
    #[error("pack holds malformed data: {0}")]
    PackData(String),
    #[error("install failed: {0}")]
    Install(String),
    #[error("checksum mismatch: expected sha256 {expected}, got {actual}")]
    Checksum { expected: String, actual: String },
    #[error("audio: {0}")]
    Audio(String),
    #[error("no offline data installed: run `qamus data install en-fr`")]
    NoPack,
}
