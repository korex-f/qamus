//! Dictionary data sources.
//!
//! A [`Source`] turns a page title into entries (definitions) and, optionally,
//! translation groups. The online Wiktionary source and the future offline
//! Kaikki source both implement it, so the [`Dictionary`](crate::Dictionary)
//! facade treats them interchangeably.

pub mod wikitext;
pub mod wiktionary;

use std::time::Duration;

use crate::model::{Entry, TranslationGroup};

pub use wiktionary::WiktionarySource;

/// Whether a source's data needs a TTL in the cache.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceKind {
    /// Fetched over the network; cached with a TTL.
    Online,
    /// Installed locally (e.g. Kaikki packs); authoritative, never expires.
    Offline,
}

impl SourceKind {
    pub fn as_str(self) -> &'static str {
        match self {
            SourceKind::Online => "online",
            SourceKind::Offline => "offline",
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum SourceError {
    /// DNS failure, refused connection, timeout: the network is not usable.
    #[error("cannot reach {host}: {reason}")]
    Offline { host: String, reason: String },
    /// HTTP 429 (or 503 with Retry-After).
    #[error("rate limited by {host}{}", retry_after.map(|d| format!(" (retry in {}s)", d.as_secs())).unwrap_or_default())]
    RateLimited {
        host: String,
        retry_after: Option<Duration>,
    },
    #[error("unexpected HTTP status {status} from {host}")]
    Http { host: String, status: u16 },
    #[error("could not parse response from {host}: {reason}")]
    Parse { host: String, reason: String },
}

impl SourceError {
    /// Errors where serving stale cached data is the right fallback.
    pub fn is_transient(&self) -> bool {
        matches!(
            self,
            SourceError::Offline { .. } | SourceError::RateLimited { .. }
        )
    }
}

pub trait Source: Send + Sync {
    /// Stable identifier, also the cache's `sources.name`: `wiktionary`, `kaikki-fr`, …
    fn id(&self) -> &'static str;

    fn kind(&self) -> SourceKind;

    /// Definitions for an exact page title. `Ok(None)` means "no such page".
    fn lookup(&self, title: &str) -> Result<Option<Vec<Entry>>, SourceError>;

    /// Translation tables for an exact English page title.
    /// `Ok(None)`: no such page, or the source has no translations.
    fn translations(&self, _title: &str) -> Result<Option<Vec<TranslationGroup>>, SourceError> {
        Ok(None)
    }

    /// Whether [`Source::translations`] is implemented.
    fn has_translations(&self) -> bool {
        false
    }
}
