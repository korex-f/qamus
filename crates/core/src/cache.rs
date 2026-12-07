//! SQLite cache for the online REST fallback. Schema: `migrations/cache/*.sql`.
//!
//! One row per `(source, title)` fetched, including negative results. Entries
//! are stored as one JSON array per row.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::Error;
use crate::model::{Entry, LangCode, Sense};

/// Ordered migrations; index + 1 is the resulting `PRAGMA user_version`.
const MIGRATIONS: &[&str] = &[include_str!("../migrations/cache/0001_init.sql")];

/// How long online results stay fresh.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ttl {
    pub found: Duration,
    pub not_found: Duration,
}

impl Default for Ttl {
    fn default() -> Self {
        Self {
            found: Duration::from_secs(30 * 24 * 3600),
            not_found: Duration::from_secs(24 * 3600),
        }
    }
}

impl Ttl {
    pub fn is_fresh(&self, status: &CachedStatus, now: i64) -> bool {
        let ttl = if status.found {
            self.found
        } else {
            self.not_found
        };
        now.saturating_sub(status.fetched_at) < ttl.as_secs() as i64
    }
}

/// Bookkeeping for one cached title.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CachedStatus {
    pub found: bool,
    pub fetched_at: i64,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Stats {
    pub path: Option<PathBuf>,
    pub size_bytes: u64,
    pub lookups_found: u64,
    pub lookups_not_found: u64,
    pub lookups_expired: u64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct ClearReport {
    pub lookups: u64,
}

pub fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Cache-private JSON shape of an [`Entry`]. Unlike `Entry`'s public
/// `Serialize` (the `--json` contract, which omits `word` and `lang`), this
/// keeps them so a row round-trips on its own.
#[derive(Serialize)]
struct StoredEntryRef<'a> {
    word: &'a str,
    lang: &'a LangCode,
    pos: &'a str,
    pos_label: &'a str,
    senses: &'a [Sense],
}

#[derive(Deserialize)]
struct StoredEntry {
    word: String,
    lang: LangCode,
    pos: String,
    pos_label: String,
    senses: Vec<Sense>,
}

pub struct Cache {
    conn: Connection,
    path: Option<PathBuf>,
}

impl Cache {
    /// Open (creating directories and schema as needed) the database at `path`.
    pub fn open(path: &Path) -> Result<Self, Error> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        Self::init(conn, Some(path.to_owned()))
    }

    /// Open the default database at `$XDG_CACHE_HOME/qamus/cache.sqlite3`.
    pub fn open_default() -> Result<Self, Error> {
        let path = crate::paths::cache_db().ok_or(Error::NoCacheDir)?;
        Self::open(&path)
    }

    pub fn open_in_memory() -> Result<Self, Error> {
        Self::init(Connection::open_in_memory()?, None)
    }

    fn init(mut conn: Connection, path: Option<PathBuf>) -> Result<Self, Error> {
        conn.busy_timeout(Duration::from_secs(3))?;
        migrate(&mut conn)?;
        Ok(Self { conn, path })
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub fn schema_version(&self) -> Result<u32, Error> {
        Ok(self
            .conn
            .pragma_query_value(None, "user_version", |r| r.get(0))?)
    }

    /// Bookkeeping for `(source, title)`, if this title was ever fetched.
    pub fn status(&self, source: &str, title: &str) -> Result<Option<CachedStatus>, Error> {
        Ok(self
            .conn
            .query_row(
                "SELECT status, fetched_at FROM rest_cache WHERE source = ?1 AND title = ?2",
                params![source, title],
                |r| {
                    Ok(CachedStatus {
                        found: r.get::<_, String>(0)? == "found",
                        fetched_at: r.get(1)?,
                    })
                },
            )
            .optional()?)
    }

    /// Entries cached for `(source, title)`; empty when absent or not found.
    pub fn entries(&self, source: &str, title: &str) -> Result<Vec<Entry>, Error> {
        let json: Option<String> = self
            .conn
            .query_row(
                "SELECT entries FROM rest_cache WHERE source = ?1 AND title = ?2",
                params![source, title],
                |r| r.get(0),
            )
            .optional()?
            .flatten();
        let Some(json) = json else {
            return Ok(Vec::new());
        };
        let stored: Vec<StoredEntry> = serde_json::from_str(&json)?;
        Ok(stored
            .into_iter()
            .map(|s| Entry {
                word: s.word,
                lang: s.lang,
                pos: s.pos,
                pos_label: s.pos_label,
                senses: s.senses,
            })
            .collect())
    }

    /// Store (or replace) the entries for `(source, title)` and mark it found.
    pub fn store_found(
        &mut self,
        source: &str,
        title: &str,
        entries: &[Entry],
        now: i64,
    ) -> Result<(), Error> {
        let stored: Vec<StoredEntryRef<'_>> = entries
            .iter()
            .map(|e| StoredEntryRef {
                word: &e.word,
                lang: &e.lang,
                pos: &e.pos,
                pos_label: &e.pos_label,
                senses: &e.senses,
            })
            .collect();
        let json = serde_json::to_string(&stored)?;
        self.put(source, title, "found", now, Some(&json))
    }

    /// Record that `source` has no page `title` (negative cache).
    pub fn store_not_found(&mut self, source: &str, title: &str, now: i64) -> Result<(), Error> {
        self.put(source, title, "not_found", now, None)
    }

    fn put(
        &mut self,
        source: &str,
        title: &str,
        status: &str,
        now: i64,
        entries: Option<&str>,
    ) -> Result<(), Error> {
        self.conn.execute(
            "INSERT OR REPLACE INTO rest_cache (source, title, status, fetched_at, entries)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![source, title, status, now, entries],
        )?;
        Ok(())
    }

    pub fn stats(&self, ttl: &Ttl, now: i64) -> Result<Stats, Error> {
        let count = |status: &str| -> Result<u64, Error> {
            Ok(self.conn.query_row(
                "SELECT COUNT(*) FROM rest_cache WHERE status = ?1",
                [status],
                |r| r.get::<_, i64>(0),
            )? as u64)
        };
        let page_count: i64 = self
            .conn
            .pragma_query_value(None, "page_count", |r| r.get(0))?;
        let page_size: i64 = self
            .conn
            .pragma_query_value(None, "page_size", |r| r.get(0))?;
        let expired: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM rest_cache WHERE
               (status = 'found' AND fetched_at <= ?1) OR (status = 'not_found' AND fetched_at <= ?2)",
            params![
                now - ttl.found.as_secs() as i64,
                now - ttl.not_found.as_secs() as i64
            ],
            |r| r.get(0),
        )?;
        let wal = self
            .path
            .as_ref()
            .and_then(|p| std::fs::metadata(p.with_extension("sqlite3-wal")).ok())
            .map_or(0, |m| m.len());
        Ok(Stats {
            path: self.path.clone(),
            size_bytes: (page_count * page_size) as u64 + wal,
            lookups_found: count("found")?,
            lookups_not_found: count("not_found")?,
            lookups_expired: expired as u64,
        })
    }

    /// Delete every cached row and reclaim the space.
    pub fn clear(&mut self) -> Result<ClearReport, Error> {
        let lookups = self.conn.execute("DELETE FROM rest_cache", [])? as u64;
        self.conn.execute_batch("VACUUM")?;
        Ok(ClearReport { lookups })
    }
}

fn migrate(conn: &mut Connection) -> Result<(), Error> {
    let current: u32 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
    let supported = MIGRATIONS.len() as u32;
    if current > supported {
        return Err(Error::SchemaTooNew {
            found: current,
            supported,
        });
    }
    for (i, sql) in MIGRATIONS.iter().enumerate().skip(current as usize) {
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", (i + 1) as u32)?;
        tx.commit()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Example;

    fn code(c: &str) -> LangCode {
        c.parse().unwrap()
    }

    fn entry(word: &str, lang: &str) -> Entry {
        Entry {
            word: word.into(),
            lang: code(lang),
            pos: "noun".into(),
            pos_label: "Noun".into(),
            senses: vec![Sense {
                gloss: "house".into(),
                tags: vec!["countable".into()],
                examples: vec![Example {
                    text: "une maison".into(),
                    translation: Some("a house".into()),
                }],
                subsenses: vec![Sense {
                    gloss: "dynasty".into(),
                    ..Sense::default()
                }],
            }],
        }
    }

    #[test]
    fn migrations_are_idempotent() {
        let mut c = Cache::open_in_memory().unwrap();
        assert_eq!(c.schema_version().unwrap(), MIGRATIONS.len() as u32);
        migrate(&mut c.conn).unwrap();
        assert_eq!(c.schema_version().unwrap(), MIGRATIONS.len() as u32);
    }

    #[test]
    fn rejects_newer_schema() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.pragma_update(None, "user_version", 99).unwrap();
        assert!(matches!(
            migrate(&mut conn),
            Err(Error::SchemaTooNew { found: 99, .. })
        ));
    }

    #[test]
    fn entries_round_trip_with_word_and_lang() {
        let mut c = Cache::open_in_memory().unwrap();
        let e = entry("maison", "fr");
        c.store_found("wiktionary", "maison", std::slice::from_ref(&e), 100)
            .unwrap();
        assert_eq!(c.entries("wiktionary", "maison").unwrap(), vec![e]);
        assert_eq!(
            c.status("wiktionary", "maison").unwrap(),
            Some(CachedStatus {
                found: true,
                fetched_at: 100
            })
        );
        assert!(c.entries("wiktionary", "absent").unwrap().is_empty());
        assert_eq!(c.status("wiktionary", "absent").unwrap(), None);
    }

    #[test]
    fn refresh_replaces_row() {
        let mut c = Cache::open_in_memory().unwrap();
        c.store_found("wiktionary", "maison", &[entry("maison", "fr")], 1)
            .unwrap();
        c.store_found("wiktionary", "maison", &[entry("maison", "en")], 2)
            .unwrap();
        let got = c.entries("wiktionary", "maison").unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].lang, code("en"));
        let stats = c.stats(&Ttl::default(), 2).unwrap();
        assert_eq!(stats.lookups_found, 1);
        assert_eq!(
            c.status("wiktionary", "maison")
                .unwrap()
                .unwrap()
                .fetched_at,
            2
        );
    }

    #[test]
    fn negative_cache_and_ttl() {
        let mut c = Cache::open_in_memory().unwrap();
        c.store_not_found("wiktionary", "zzqqxx", 1_000).unwrap();
        let st = c.status("wiktionary", "zzqqxx").unwrap().unwrap();
        assert!(!st.found);
        assert!(c.entries("wiktionary", "zzqqxx").unwrap().is_empty());
        let ttl = Ttl::default();
        assert!(ttl.is_fresh(&st, 1_000 + 3600));
        assert!(!ttl.is_fresh(&st, 1_000 + 2 * 24 * 3600));
        let found = CachedStatus {
            found: true,
            fetched_at: 1_000,
        };
        assert!(ttl.is_fresh(&found, 1_000 + 2 * 24 * 3600));
        let stats = c.stats(&ttl, 1_000 + 2 * 24 * 3600).unwrap();
        assert_eq!((stats.lookups_not_found, stats.lookups_expired), (1, 1));
    }

    #[test]
    fn clear_removes_everything() {
        let mut c = Cache::open_in_memory().unwrap();
        c.store_found("wiktionary", "maison", &[entry("maison", "fr")], 1)
            .unwrap();
        c.store_not_found("wiktionary", "zzqqxx", 1).unwrap();
        assert_eq!(c.clear().unwrap(), ClearReport { lookups: 2 });
        assert!(c.entries("wiktionary", "maison").unwrap().is_empty());
        assert_eq!(c.status("wiktionary", "zzqqxx").unwrap(), None);
        assert_eq!(c.stats(&Ttl::default(), 1).unwrap().lookups_found, 0);
    }
}
