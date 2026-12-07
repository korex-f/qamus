//! SQLite cache and (future) offline store. Schema: `migrations/*.sql`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::Serialize;

use crate::Error;
use crate::model::{Entry, Example, Lang, Sense, Translation, TranslationGroup};
use crate::normalize::search_key;
use crate::source::SourceKind;

/// Ordered migrations; index + 1 is the resulting `PRAGMA user_version`.
const MIGRATIONS: &[&str] = &[include_str!("../migrations/0001_init.sql")];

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

/// Bookkeeping row for an online lookup.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CachedStatus {
    pub found: bool,
    pub fetched_at: i64,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Stats {
    pub path: Option<PathBuf>,
    pub size_bytes: u64,
    pub entries: u64,
    pub senses: u64,
    pub examples: u64,
    pub translations: u64,
    pub lookups_found: u64,
    pub lookups_not_found: u64,
    pub lookups_expired: u64,
    pub sources: Vec<SourceStats>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SourceStats {
    pub name: String,
    pub kind: String,
    pub entries: u64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct ClearReport {
    pub lookups: u64,
    pub entries: u64,
}

pub fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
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

    /// Open the default database at `$XDG_CACHE_HOME/qamus/qamus.sqlite3`.
    pub fn open_default() -> Result<Self, Error> {
        let path = crate::paths::cache_db().ok_or(Error::NoCacheDir)?;
        Self::open(&path)
    }

    pub fn open_in_memory() -> Result<Self, Error> {
        Self::init(Connection::open_in_memory()?, None)
    }

    fn init(mut conn: Connection, path: Option<PathBuf>) -> Result<Self, Error> {
        conn.pragma_update(None, "foreign_keys", "ON")?;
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

    /// Lookup bookkeeping for `(source, query)`, if this title was ever fetched.
    pub fn status(&self, source: &str, query: &str) -> Result<Option<CachedStatus>, Error> {
        Ok(self
            .conn
            .query_row(
                "SELECT l.status, l.fetched_at FROM lookups l JOIN sources s ON s.id = l.source_id
                 WHERE s.name = ?1 AND l.query = ?2",
                params![source, query],
                |r| {
                    Ok(CachedStatus {
                        found: r.get::<_, String>(0)? == "found",
                        fetched_at: r.get(1)?,
                    })
                },
            )
            .optional()?)
    }

    /// Entries stored for `word` by `source`, in page order.
    pub fn entries(&self, source: &str, word: &str) -> Result<Vec<Entry>, Error> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT e.id, e.lang, e.pos, e.pos_label FROM entries e JOIN sources s ON s.id = e.source_id
             WHERE s.name = ?1 AND e.word = ?2 ORDER BY e.ord",
        )?;
        let rows = stmt
            .query_map(params![source, word], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;

        let mut entries = Vec::with_capacity(rows.len());
        for (id, lang, pos, pos_label) in rows {
            let Some(lang) = Lang::from_code(&lang) else {
                continue;
            };
            entries.push(Entry {
                word: word.to_owned(),
                lang,
                pos,
                pos_label,
                senses: self.senses(id)?,
            });
        }
        Ok(entries)
    }

    fn senses(&self, entry_id: i64) -> Result<Vec<Sense>, Error> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, parent_id, gloss, tags FROM senses WHERE entry_id = ?1 ORDER BY ord",
        )?;
        let rows = stmt
            .query_map([entry_id], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, Option<i64>>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, Option<String>>(3)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;

        let mut stmt = self.conn.prepare_cached(
            "SELECT x.sense_id, x.text, x.translation FROM examples x JOIN senses s ON s.id = x.sense_id
             WHERE s.entry_id = ?1 ORDER BY x.sense_id, x.ord",
        )?;
        let mut examples: HashMap<i64, Vec<Example>> = HashMap::new();
        for row in stmt.query_map([entry_id], |r| {
            Ok((r.get::<_, i64>(0)?, r.get(1)?, r.get(2)?))
        })? {
            let (sense_id, text, translation) = row?;
            examples
                .entry(sense_id)
                .or_default()
                .push(Example { text, translation });
        }

        // Build the tree: children keyed by parent, in `ord` order.
        let mut children: HashMap<Option<i64>, Vec<(i64, Sense)>> = HashMap::new();
        for (id, parent, gloss, tags) in rows {
            let sense = Sense {
                gloss,
                tags: tags.as_deref().map(parse_tags).unwrap_or_default(),
                examples: examples.remove(&id).unwrap_or_default(),
                subsenses: Vec::new(),
            };
            children.entry(parent).or_default().push((id, sense));
        }
        fn build(
            parent: Option<i64>,
            children: &mut HashMap<Option<i64>, Vec<(i64, Sense)>>,
        ) -> Vec<Sense> {
            let Some(list) = children.remove(&parent) else {
                return Vec::new();
            };
            list.into_iter()
                .map(|(id, mut s)| {
                    s.subsenses = build(Some(id), children);
                    s
                })
                .collect()
        }
        Ok(build(None, &mut children))
    }

    /// Replace everything `source` holds for `query` with `entries`, mark it found.
    pub fn store_entries(
        &mut self,
        source: &str,
        kind: SourceKind,
        query: &str,
        entries: &[Entry],
        now: i64,
    ) -> Result<(), Error> {
        let tx = self.conn.transaction()?;
        let source_id = replace_start(&tx, source, kind, query)?;
        for (ord, e) in entries.iter().enumerate() {
            let entry_id = insert_entry(&tx, source_id, query, e.lang, &e.pos, &e.pos_label, ord)?;
            for (i, s) in e.senses.iter().enumerate() {
                insert_sense(&tx, entry_id, None, i, s)?;
            }
        }
        mark(&tx, source_id, query, true, now)?;
        tx.commit()?;
        Ok(())
    }

    /// Record that `source` has no page `query` (negative cache).
    pub fn store_not_found(
        &mut self,
        source: &str,
        kind: SourceKind,
        query: &str,
        now: i64,
    ) -> Result<(), Error> {
        let tx = self.conn.transaction()?;
        let source_id = replace_start(&tx, source, kind, query)?;
        mark(&tx, source_id, query, false, now)?;
        tx.commit()?;
        Ok(())
    }

    /// Translation groups stored for English `word` by `source`, in page order.
    pub fn translations(&self, source: &str, word: &str) -> Result<Vec<TranslationGroup>, Error> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT e.pos, e.pos_label, t.group_ord, t.sense_hint, t.target_lang, t.target_word,
                    t.alt, t.roman, t.tags
             FROM translations t
             JOIN entries e ON e.id = t.entry_id
             JOIN sources s ON s.id = e.source_id
             WHERE s.name = ?1 AND e.word = ?2
             ORDER BY t.group_ord, t.ord",
        )?;
        let mut groups: Vec<TranslationGroup> = Vec::new();
        let mut last_group: Option<i64> = None;
        let mut rows = stmt.query(params![source, word])?;
        while let Some(r) = rows.next()? {
            let group_ord: i64 = r.get(2)?;
            if last_group != Some(group_ord) {
                last_group = Some(group_ord);
                groups.push(TranslationGroup {
                    pos: r.get(0)?,
                    pos_label: r.get(1)?,
                    sense: r.get(3)?,
                    translations: Vec::new(),
                    see: Vec::new(),
                });
            }
            let group = groups.last_mut().expect("pushed above");
            let target_word: String = r.get(5)?;
            let tags = r
                .get::<_, Option<String>>(8)?
                .as_deref()
                .map(parse_tags)
                .unwrap_or_default();
            if tags.iter().any(|t| t == "see") {
                group.see.push(target_word);
                continue;
            }
            let Some(lang) = Lang::from_code(&r.get::<_, String>(4)?) else {
                continue;
            };
            group.translations.push(Translation {
                lang,
                word: target_word,
                alt: r.get(6)?,
                roman: r.get(7)?,
                gender: (!tags.is_empty()).then(|| tags.join(", ")),
            });
        }
        Ok(groups)
    }

    /// Replace the translation groups `source` holds for English `query`, mark it found.
    pub fn store_translations(
        &mut self,
        source: &str,
        kind: SourceKind,
        query: &str,
        groups: &[TranslationGroup],
        now: i64,
    ) -> Result<(), Error> {
        let tx = self.conn.transaction()?;
        let source_id = replace_start(&tx, source, kind, query)?;
        // One stub entry (no senses) per part of speech, in order of appearance.
        let mut entry_ids: HashMap<&str, i64> = HashMap::new();
        for (group_ord, g) in groups.iter().enumerate() {
            let entry_id = match entry_ids.get(g.pos.as_str()) {
                Some(&id) => id,
                None => {
                    let id = insert_entry(
                        &tx,
                        source_id,
                        query,
                        Lang::En,
                        &g.pos,
                        &g.pos_label,
                        entry_ids.len(),
                    )?;
                    entry_ids.insert(&g.pos, id);
                    id
                }
            };
            let mut insert = tx.prepare_cached(
                "INSERT INTO translations (entry_id, group_ord, ord, sense_hint, target_lang,
                    target_word, target_word_norm, alt, roman, tags)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            )?;
            let mut ord: i64 = 0;
            for t in &g.translations {
                let tags = t.gender.as_deref().map(|g| {
                    serde_json::to_string(&g.split(", ").collect::<Vec<_>>()).unwrap_or_default()
                });
                insert.execute(params![
                    entry_id,
                    group_ord as i64,
                    ord,
                    g.sense,
                    t.lang.code(),
                    t.word,
                    search_key(&t.word),
                    t.alt,
                    t.roman,
                    tags
                ])?;
                ord += 1;
            }
            for see in &g.see {
                insert.execute(params![
                    entry_id,
                    group_ord as i64,
                    ord,
                    g.sense,
                    "en",
                    see,
                    search_key(see),
                    None::<String>,
                    None::<String>,
                    r#"["see"]"#
                ])?;
                ord += 1;
            }
        }
        mark(&tx, source_id, query, true, now)?;
        tx.commit()?;
        Ok(())
    }

    pub fn stats(&self, ttl: &Ttl, now: i64) -> Result<Stats, Error> {
        let count = |sql: &str| -> Result<u64, Error> {
            Ok(self.conn.query_row(sql, [], |r| r.get::<_, i64>(0))? as u64)
        };
        let page_count: i64 = self
            .conn
            .pragma_query_value(None, "page_count", |r| r.get(0))?;
        let page_size: i64 = self
            .conn
            .pragma_query_value(None, "page_size", |r| r.get(0))?;
        let expired: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM lookups WHERE
               (status = 'found' AND fetched_at <= ?1) OR (status = 'not_found' AND fetched_at <= ?2)",
            params![
                now - ttl.found.as_secs() as i64,
                now - ttl.not_found.as_secs() as i64
            ],
            |r| r.get(0),
        )?;
        let mut stmt = self.conn.prepare(
            "SELECT s.name, s.kind, COUNT(e.id) FROM sources s LEFT JOIN entries e ON e.source_id = s.id
             GROUP BY s.id ORDER BY s.name",
        )?;
        let sources = stmt
            .query_map([], |r| {
                Ok(SourceStats {
                    name: r.get(0)?,
                    kind: r.get(1)?,
                    entries: r.get::<_, i64>(2)? as u64,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let wal = self
            .path
            .as_ref()
            .and_then(|p| std::fs::metadata(p.with_extension("sqlite3-wal")).ok())
            .map_or(0, |m| m.len());
        Ok(Stats {
            path: self.path.clone(),
            size_bytes: (page_count * page_size) as u64 + wal,
            entries: count("SELECT COUNT(*) FROM entries")?,
            senses: count("SELECT COUNT(*) FROM senses")?,
            examples: count("SELECT COUNT(*) FROM examples")?,
            translations: count("SELECT COUNT(*) FROM translations")?,
            lookups_found: count("SELECT COUNT(*) FROM lookups WHERE status = 'found'")?,
            lookups_not_found: count("SELECT COUNT(*) FROM lookups WHERE status = 'not_found'")?,
            lookups_expired: expired as u64,
            sources,
        })
    }

    /// Delete all online (cached) data. Offline packs are kept.
    pub fn clear_online(&mut self) -> Result<ClearReport, Error> {
        let tx = self.conn.transaction()?;
        let report = ClearReport {
            lookups: tx.query_row(
                "SELECT COUNT(*) FROM lookups l JOIN sources s ON s.id = l.source_id WHERE s.kind = 'online'",
                [],
                |r| r.get::<_, i64>(0),
            )? as u64,
            entries: tx.query_row(
                "SELECT COUNT(*) FROM entries e JOIN sources s ON s.id = e.source_id WHERE s.kind = 'online'",
                [],
                |r| r.get::<_, i64>(0),
            )? as u64,
        };
        tx.execute("DELETE FROM sources WHERE kind = 'online'", [])?;
        tx.commit()?;
        self.conn.execute_batch("VACUUM")?;
        Ok(report)
    }

    /// Test/maintenance hook: register a source row directly.
    pub fn ensure_source(&self, name: &str, kind: SourceKind) -> Result<i64, Error> {
        ensure_source(&self.conn, name, kind)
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

fn ensure_source(conn: &Connection, name: &str, kind: SourceKind) -> Result<i64, Error> {
    conn.execute(
        "INSERT INTO sources (name, kind) VALUES (?1, ?2) ON CONFLICT (name) DO NOTHING",
        params![name, kind.as_str()],
    )?;
    Ok(
        conn.query_row("SELECT id FROM sources WHERE name = ?1", [name], |r| {
            r.get(0)
        })?,
    )
}

/// Start a refresh: ensure the source row, drop its old rows for `query`.
fn replace_start(
    tx: &Transaction<'_>,
    source: &str,
    kind: SourceKind,
    query: &str,
) -> Result<i64, Error> {
    let source_id = ensure_source(tx, source, kind)?;
    tx.execute(
        "DELETE FROM entries WHERE source_id = ?1 AND word = ?2",
        params![source_id, query],
    )?;
    Ok(source_id)
}

fn mark(
    tx: &Transaction<'_>,
    source_id: i64,
    query: &str,
    found: bool,
    now: i64,
) -> Result<(), Error> {
    tx.execute(
        "INSERT INTO lookups (source_id, query, status, fetched_at) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (source_id, query) DO UPDATE SET status = excluded.status, fetched_at = excluded.fetched_at",
        params![source_id, query, if found { "found" } else { "not_found" }, now],
    )?;
    Ok(())
}

fn insert_entry(
    tx: &Transaction<'_>,
    source_id: i64,
    word: &str,
    lang: Lang,
    pos: &str,
    pos_label: &str,
    ord: usize,
) -> Result<i64, Error> {
    tx.prepare_cached(
        "INSERT INTO entries (source_id, word, word_norm, lang, pos, pos_label, ord)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
    )?
    .execute(params![
        source_id,
        word,
        search_key(word),
        lang.code(),
        pos,
        pos_label,
        ord as i64
    ])?;
    Ok(tx.last_insert_rowid())
}

fn insert_sense(
    tx: &Transaction<'_>,
    entry_id: i64,
    parent: Option<i64>,
    ord: usize,
    sense: &Sense,
) -> Result<(), Error> {
    let tags =
        (!sense.tags.is_empty()).then(|| serde_json::to_string(&sense.tags).unwrap_or_default());
    tx.prepare_cached(
        "INSERT INTO senses (entry_id, parent_id, ord, gloss, tags) VALUES (?1, ?2, ?3, ?4, ?5)",
    )?
    .execute(params![entry_id, parent, ord as i64, sense.gloss, tags])?;
    let sense_id = tx.last_insert_rowid();
    {
        let mut ex = tx.prepare_cached(
            "INSERT INTO examples (sense_id, ord, text, translation) VALUES (?1, ?2, ?3, ?4)",
        )?;
        for (i, e) in sense.examples.iter().enumerate() {
            ex.execute(params![sense_id, i as i64, e.text, e.translation])?;
        }
    }
    for (i, sub) in sense.subsenses.iter().enumerate() {
        insert_sense(tx, entry_id, Some(sense_id), i, sub)?;
    }
    Ok(())
}

fn parse_tags(json: &str) -> Vec<String> {
    serde_json::from_str(json).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(word: &str, lang: Lang) -> Entry {
        Entry {
            word: word.into(),
            lang,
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
    fn entries_round_trip() {
        let mut c = Cache::open_in_memory().unwrap();
        let e = entry("maison", Lang::Fr);
        c.store_entries(
            "wiktionary",
            SourceKind::Online,
            "maison",
            std::slice::from_ref(&e),
            100,
        )
        .unwrap();
        assert_eq!(c.entries("wiktionary", "maison").unwrap(), vec![e]);
        assert_eq!(
            c.status("wiktionary", "maison").unwrap(),
            Some(CachedStatus {
                found: true,
                fetched_at: 100
            })
        );
    }

    #[test]
    fn refresh_replaces_rows() {
        let mut c = Cache::open_in_memory().unwrap();
        c.store_entries(
            "wiktionary",
            SourceKind::Online,
            "maison",
            &[entry("maison", Lang::Fr)],
            1,
        )
        .unwrap();
        c.store_entries(
            "wiktionary",
            SourceKind::Online,
            "maison",
            &[entry("maison", Lang::En)],
            2,
        )
        .unwrap();
        let got = c.entries("wiktionary", "maison").unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].lang, Lang::En);
        assert_eq!(c.stats(&Ttl::default(), 2).unwrap().senses, 2);
    }

    #[test]
    fn negative_cache_and_ttl() {
        let mut c = Cache::open_in_memory().unwrap();
        c.store_not_found("wiktionary", SourceKind::Online, "zzqqxx", 1_000)
            .unwrap();
        let st = c.status("wiktionary", "zzqqxx").unwrap().unwrap();
        assert!(!st.found);
        let ttl = Ttl::default();
        assert!(ttl.is_fresh(&st, 1_000 + 3600));
        assert!(!ttl.is_fresh(&st, 1_000 + 2 * 24 * 3600));
        let found = CachedStatus {
            found: true,
            fetched_at: 1_000,
        };
        assert!(ttl.is_fresh(&found, 1_000 + 2 * 24 * 3600));
        assert_eq!(
            c.stats(&ttl, 1_000 + 2 * 24 * 3600)
                .unwrap()
                .lookups_expired,
            1
        );
    }

    #[test]
    fn translations_round_trip() {
        let mut c = Cache::open_in_memory().unwrap();
        let groups = vec![
            TranslationGroup {
                pos: "verb".into(),
                pos_label: "Verb".into(),
                sense: Some("to move quickly".into()),
                translations: vec![
                    Translation {
                        lang: Lang::Fr,
                        word: "courir".into(),
                        alt: None,
                        roman: None,
                        gender: None,
                    },
                    Translation {
                        lang: Lang::Ar,
                        word: "رَكَضَ".into(),
                        alt: None,
                        roman: Some("rakaḍa".into()),
                        gender: None,
                    },
                ],
                see: vec![],
            },
            TranslationGroup {
                pos: "noun".into(),
                pos_label: "Noun".into(),
                sense: Some("genre".into()),
                translations: vec![Translation {
                    lang: Lang::Fr,
                    word: "maison".into(),
                    alt: None,
                    roman: None,
                    gender: Some("f".into()),
                }],
                see: vec!["house music".into()],
            },
        ];
        c.store_translations(
            "wiktionary/translations",
            SourceKind::Online,
            "run",
            &groups,
            5,
        )
        .unwrap();
        assert_eq!(
            c.translations("wiktionary/translations", "run").unwrap(),
            groups
        );
        // Stub entries don't leak into definition lookups of the other source.
        assert!(c.entries("wiktionary", "run").unwrap().is_empty());
    }

    #[test]
    fn clear_keeps_offline_sources() {
        let mut c = Cache::open_in_memory().unwrap();
        c.store_entries(
            "wiktionary",
            SourceKind::Online,
            "maison",
            &[entry("maison", Lang::Fr)],
            1,
        )
        .unwrap();
        c.store_entries(
            "kaikki-fr",
            SourceKind::Offline,
            "maison",
            &[entry("maison", Lang::Fr)],
            1,
        )
        .unwrap();
        let report = c.clear_online().unwrap();
        assert_eq!(
            report,
            ClearReport {
                lookups: 1,
                entries: 1
            }
        );
        assert!(c.entries("wiktionary", "maison").unwrap().is_empty());
        assert_eq!(c.entries("kaikki-fr", "maison").unwrap().len(), 1);
        let stats = c.stats(&Ttl::default(), 1).unwrap();
        assert_eq!((stats.senses, stats.examples), (2, 1));
    }
}
