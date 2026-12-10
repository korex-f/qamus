//! SQLite writer: the pack schema plus batched inserts.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::Path;

use anyhow::{Context, Result};
use rusqlite::{Connection, params};

use crate::audio;
use crate::kaikki::Sound;

/// Commit every this many input lines.
pub const COMMIT_EVERY: usize = 5_000;

/// Rows removed by [`Db::slim`].
#[derive(Debug, Default, Clone, Copy)]
pub struct SlimStats {
    pub headwords: i64,
    pub sections: i64,
    pub senses: i64,
}

pub struct Head {
    pub id: i64,
    next_ord: i64,
}

pub struct NewTranslation<'a> {
    pub section_id: i64,
    pub sense_id: Option<i64>,
    pub group_ord: i64,
    pub ord: i64,
    pub indicator: Option<&'a str>,
    pub target_lang: &'a str,
    pub word: &'a str,
    pub gender: Option<&'a str>,
    pub labels: &'a [String],
    pub note: Option<&'a str>,
    pub collocates: Option<&'a [String]>,
    pub origin: &'a str,
    pub origin_sense_id: Option<i64>,
}

pub struct NewExample<'a> {
    pub sense_id: Option<i64>,
    pub translation_id: Option<i64>,
    pub section_id: i64,
    pub ord: i64,
    pub text: &'a str,
    pub text_lang: &'a str,
    pub translation: Option<&'a str>,
    pub matched: &'a str,
}

pub struct Db {
    pub conn: Connection,
    heads: RefCell<HashMap<(&'static str, String), Head>>,
    /// Recordings dropped for a bad URL (see `audio::rel_path`).
    pub audio_rejected: Cell<u64>,
}

fn json_or_null(v: &[String]) -> Option<String> {
    (!v.is_empty()).then(|| serde_json::to_string(v).unwrap_or_default())
}

impl Db {
    pub fn create(path: &Path) -> Result<Db> {
        if path.exists() {
            std::fs::remove_file(path)
                .with_context(|| format!("removing existing {}", path.display()))?;
        }
        let conn =
            Connection::open(path).with_context(|| format!("creating {}", path.display()))?;
        // foreign_keys=OFF: the bundled SQLite enforces FKs by default, and every
        // DELETE in slim() would scan child tables through unindexed columns
        // (senses.parent_id, form_index.headword_id): hours instead of seconds.
        // Integrity is the importer's job; slim() checks for dangling rows.
        conn.execute_batch(
            "PRAGMA journal_mode=OFF; PRAGMA synchronous=OFF; PRAGMA foreign_keys=OFF;",
        )?;
        conn.execute_batch(qamus_core::PACK_SCHEMA_SQL)?;
        conn.execute_batch(
            "CREATE TEMP TABLE stub_forms (lang TEXT NOT NULL, form_norm TEXT NOT NULL, lemma TEXT NOT NULL, tags TEXT);",
        )?;
        conn.execute_batch("BEGIN")?;
        Ok(Db {
            conn,
            heads: RefCell::new(HashMap::new()),
            audio_rejected: Cell::new(0),
        })
    }

    pub fn commit_and_continue(&self) -> Result<()> {
        self.conn.execute_batch("COMMIT; BEGIN")?;
        Ok(())
    }

    /// Headword id and the next section ordinal (incremented per call).
    pub fn head_for_section(&self, lang: &'static str, word: &str) -> Result<(i64, i64)> {
        let key = (lang, word.to_owned());
        let mut heads = self.heads.borrow_mut();
        if !heads.contains_key(&key) {
            self.conn
                .prepare_cached(
                    "INSERT INTO headwords (lang, word, word_norm) VALUES (?1, ?2, ?3)",
                )?
                .execute(params![lang, word, qamus_core::normalize::search_key(word)])?;
            let id = self.conn.last_insert_rowid();
            heads.insert(key.clone(), Head { id, next_ord: 0 });
        }
        let h = heads.get_mut(&key).expect("just inserted");
        let ord = h.next_ord;
        h.next_ord += 1;
        Ok((h.id, ord))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn section(
        &self,
        headword_id: i64,
        ord: i64,
        pos: &str,
        pos_label: &str,
        etym_no: Option<i64>,
        head: Option<&str>,
        ipa: &str,
        forms: &str,
    ) -> Result<i64> {
        self.conn
            .prepare_cached(
                "INSERT INTO pos_sections (headword_id, ord, pos, pos_label, etym_no, head, ipa, forms) \
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
            )?
            .execute(params![
                headword_id,
                ord,
                pos,
                pos_label,
                etym_no,
                head,
                Some(ipa).filter(|s| *s != "[]"),
                Some(forms).filter(|s| *s != "[]")
            ])?;
        Ok(self.conn.last_insert_rowid())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn sense(
        &self,
        section_id: i64,
        parent_id: Option<i64>,
        ord: i64,
        gloss: &str,
        labels: &[String],
        domains: &[String],
        qualifier: Option<&str>,
        kaikki_id: Option<&str>,
    ) -> Result<i64> {
        self.conn
            .prepare_cached(
                "INSERT INTO senses (section_id, parent_id, ord, gloss, labels, domains, qualifier, kaikki_id) \
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
            )?
            .execute(params![
                section_id,
                parent_id,
                ord,
                gloss,
                json_or_null(labels),
                json_or_null(domains),
                qualifier,
                kaikki_id
            ])?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn translation(&self, t: &NewTranslation<'_>) -> Result<i64> {
        self.conn
            .prepare_cached(
                "INSERT INTO translations (section_id, sense_id, group_ord, ord, indicator, target_lang, word, word_norm, \
                 gender, labels, note, collocates, origin, origin_sense_id) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)",
            )?
            .execute(params![
                t.section_id,
                t.sense_id,
                t.group_ord,
                t.ord,
                t.indicator,
                t.target_lang,
                t.word,
                qamus_core::normalize::search_key(t.word),
                t.gender,
                json_or_null(t.labels),
                t.note,
                t.collocates.and_then(json_or_null),
                t.origin,
                t.origin_sense_id
            ])?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn example(&self, e: &NewExample<'_>) -> Result<()> {
        self.conn
            .prepare_cached(
                "INSERT INTO examples (sense_id, translation_id, section_id, ord, text, text_lang, translation, source, matched) \
                 VALUES (?1,?2,?3,?4,?5,?6,?7,'wiktionary',?8)",
            )?
            .execute(params![
                e.sense_id,
                e.translation_id,
                e.section_id,
                e.ord,
                e.text,
                e.text_lang,
                e.translation,
                e.matched
            ])?;
        Ok(())
    }

    /// Record the recordings of one Kaikki line as candidates of the headword
    /// (a file seen again for the same headword is ignored). `select_audio`
    /// reduces them at the end.
    pub fn audio(&self, headword_id: i64, lang: &str, sounds: &[Sound]) -> Result<()> {
        let (cands, rejected) = audio::candidates(lang, sounds);
        self.audio_rejected
            .set(self.audio_rejected.get() + rejected);
        let mut stmt = self.conn.prepare_cached(
            "INSERT OR IGNORE INTO audio (headword_id, ord, file, ogg, mp3, accents) \
             VALUES (?1, 0, ?2, ?3, ?4, ?5)",
        )?;
        for c in cands {
            stmt.execute(params![
                headword_id,
                c.file,
                c.ogg,
                c.mp3,
                json_or_null(&c.accents)
            ])?;
        }
        Ok(())
    }

    /// Reduce each headword's candidates to `audio::select` and number them
    /// (`ord`). Returns the rows kept. Run after slimming.
    pub fn select_audio(&self) -> Result<i64> {
        let mut keep: Vec<(i64, i64)> = Vec::new(); // (id, ord)
        let mut drop: Vec<i64> = Vec::new();
        {
            let mut stmt = self.conn.prepare(
                "SELECT a.id, a.headword_id, h.lang, a.file, a.ogg, a.mp3, a.accents \
                 FROM audio a JOIN headwords h ON h.id = a.headword_id ORDER BY a.headword_id, a.id",
            )?;
            let mut rows = stmt.query([])?;
            let mut group: Vec<(i64, audio::Cand)> = Vec::new();
            let mut current: Option<(i64, String)> = None;
            let mut flush = |group: &mut Vec<(i64, audio::Cand)>, lang: &str| {
                let all = std::mem::take(group);
                let chosen = audio::select(lang, all.iter().map(|(_, c)| c.clone()).collect());
                for (id, c) in &all {
                    match chosen.iter().position(|k| k.file == c.file) {
                        Some(ord) => keep.push((*id, ord as i64)),
                        None => drop.push(*id),
                    }
                }
            };
            while let Some(r) = rows.next()? {
                let hid: i64 = r.get(1)?;
                let lang: String = r.get(2)?;
                if current.as_ref().is_some_and(|(h, _)| *h != hid)
                    && let Some((_, l)) = current.take()
                {
                    flush(&mut group, &l);
                }
                current = Some((hid, lang));
                let accents: Option<String> = r.get(6)?;
                group.push((
                    r.get(0)?,
                    audio::Cand {
                        file: r.get(3)?,
                        ogg: r.get(4)?,
                        mp3: r.get(5)?,
                        accents: accents
                            .and_then(|a| serde_json::from_str(&a).ok())
                            .unwrap_or_default(),
                    },
                ));
            }
            if let Some((_, l)) = current {
                flush(&mut group, &l);
            }
        }
        let mut del = self.conn.prepare("DELETE FROM audio WHERE id = ?1")?;
        for id in &drop {
            del.execute([id])?;
        }
        let mut upd = self
            .conn
            .prepare("UPDATE audio SET ord = ?2 WHERE id = ?1")?;
        for (id, ord) in &keep {
            upd.execute(params![id, ord])?;
        }
        Ok(keep.len() as i64)
    }

    pub fn synonym(&self, section_id: i64, sense_id: Option<i64>, word: &str) -> Result<()> {
        self.conn
            .prepare_cached("INSERT INTO synonyms (section_id, sense_id, word) VALUES (?1,?2,?3)")?
            .execute(params![section_id, sense_id, word])?;
        Ok(())
    }

    /// Form of a lemma, straight into `form_index` (first row wins).
    pub fn form_index(&self, form_norm: &str, headword_id: i64, tags: &[String]) -> Result<()> {
        self.conn
            .prepare_cached(
                "INSERT OR IGNORE INTO form_index (form_norm, headword_id, tags) VALUES (?1,?2,?3)",
            )?
            .execute(params![form_norm, headword_id, json_or_null(tags)])?;
        Ok(())
    }

    /// A form-of stub: resolved to a headword at the end.
    pub fn stub_form(
        &self,
        lang: &str,
        form_norm: &str,
        lemma: &str,
        tags: &[String],
    ) -> Result<()> {
        self.conn
            .prepare_cached(
                "INSERT INTO stub_forms (lang, form_norm, lemma, tags) VALUES (?1,?2,?3,?4)",
            )?
            .execute(params![lang, form_norm, lemma, json_or_null(tags)])?;
        Ok(())
    }

    /// Stub forms whose lemma exists as a headword go to `form_index`.
    pub fn resolve_stubs(&self) -> Result<usize> {
        let n = self.conn.execute(
            "INSERT OR IGNORE INTO form_index (form_norm, headword_id, tags) \
             SELECT s.form_norm, h.id, s.tags FROM stub_forms s \
             JOIN headwords h ON h.lang = s.lang AND h.word = s.lemma \
             WHERE s.form_norm <> h.word_norm",
            [],
        )?;
        Ok(n)
    }

    /// Delete every headword with no translation row in any of its sections,
    /// with its sections, senses, examples, synonyms and form_index rows.
    /// Set-based, through temp tables.
    pub fn slim(&self) -> Result<SlimStats> {
        let c = &self.conn;
        c.execute_batch(
            "CREATE TEMP TABLE keep_hw (id INTEGER PRIMARY KEY);
             INSERT OR IGNORE INTO keep_hw
               SELECT s.headword_id FROM translations t JOIN pos_sections s ON s.id = t.section_id;
             CREATE TEMP TABLE dead_hw (id INTEGER PRIMARY KEY);
             INSERT INTO dead_hw SELECT id FROM headwords WHERE id NOT IN (SELECT id FROM keep_hw);
             CREATE TEMP TABLE dead_sec (id INTEGER PRIMARY KEY);
             INSERT INTO dead_sec SELECT id FROM pos_sections WHERE headword_id IN (SELECT id FROM dead_hw);
             CREATE TEMP TABLE dead_sense (id INTEGER PRIMARY KEY);
             INSERT INTO dead_sense SELECT id FROM senses WHERE section_id IN (SELECT id FROM dead_sec);",
        )?;
        let n = |sql: &str| -> Result<i64> { Ok(c.query_row(sql, [], |r| r.get(0))?) };
        let stats = SlimStats {
            headwords: n("SELECT COUNT(*) FROM dead_hw")?,
            sections: n("SELECT COUNT(*) FROM dead_sec")?,
            senses: n("SELECT COUNT(*) FROM dead_sense")?,
        };
        // Each statement on its own, with progress on stderr. form_index has
        // no index on headword_id, so it is scanned once (NOT INDEXED) instead
        // of once per dead headword.
        for (what, sql) in [
            (
                "examples",
                "DELETE FROM examples WHERE section_id IN (SELECT id FROM dead_sec) OR sense_id IN (SELECT id FROM dead_sense)",
            ),
            (
                "synonyms",
                "DELETE FROM synonyms WHERE section_id IN (SELECT id FROM dead_sec)",
            ),
            (
                "senses",
                "DELETE FROM senses WHERE id IN (SELECT id FROM dead_sense)",
            ),
            (
                "audio",
                "DELETE FROM audio WHERE headword_id IN (SELECT id FROM dead_hw)",
            ),
            (
                "form_index",
                "DELETE FROM form_index NOT INDEXED WHERE headword_id IN (SELECT id FROM dead_hw)",
            ),
            (
                "pos_sections",
                "DELETE FROM pos_sections WHERE id IN (SELECT id FROM dead_sec)",
            ),
            (
                "headwords",
                "DELETE FROM headwords WHERE id IN (SELECT id FROM dead_hw)",
            ),
        ] {
            let t = std::time::Instant::now();
            let n = c.execute(sql, [])?;
            eprintln!(
                "slim: {what}: {n} rows deleted in {:.1}s",
                t.elapsed().as_secs_f64()
            );
        }
        c.execute_batch(
            "DROP TABLE keep_hw; DROP TABLE dead_hw; DROP TABLE dead_sec; DROP TABLE dead_sense;",
        )?;
        // Nothing may point at a removed row.
        let dangling = n("SELECT
              (SELECT COUNT(*) FROM form_index WHERE headword_id NOT IN (SELECT id FROM headwords))
            + (SELECT COUNT(*) FROM pos_sections WHERE headword_id NOT IN (SELECT id FROM headwords))
            + (SELECT COUNT(*) FROM senses WHERE section_id NOT IN (SELECT id FROM pos_sections))
            + (SELECT COUNT(*) FROM senses WHERE parent_id IS NOT NULL AND parent_id NOT IN (SELECT id FROM senses))
            + (SELECT COUNT(*) FROM translations WHERE section_id NOT IN (SELECT id FROM pos_sections))
            + (SELECT COUNT(*) FROM translations WHERE sense_id IS NOT NULL AND sense_id NOT IN (SELECT id FROM senses))
            + (SELECT COUNT(*) FROM translations WHERE origin_sense_id IS NOT NULL AND origin_sense_id NOT IN (SELECT id FROM senses))
            + (SELECT COUNT(*) FROM examples WHERE section_id IS NOT NULL AND section_id NOT IN (SELECT id FROM pos_sections))
            + (SELECT COUNT(*) FROM examples WHERE sense_id IS NOT NULL AND sense_id NOT IN (SELECT id FROM senses))
            + (SELECT COUNT(*) FROM examples WHERE translation_id IS NOT NULL AND translation_id NOT IN (SELECT id FROM translations))
            + (SELECT COUNT(*) FROM synonyms WHERE section_id NOT IN (SELECT id FROM pos_sections))
            + (SELECT COUNT(*) FROM audio WHERE headword_id NOT IN (SELECT id FROM headwords))")?;
        anyhow::ensure!(
            dangling == 0,
            "slimming left {dangling} dangling references"
        );
        Ok(stats)
    }

    pub fn meta(&self, key: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO pack_meta (key, value) VALUES (?1, ?2)",
            params![key, value],
        )?;
        Ok(())
    }

    pub fn count(&self, table: &str) -> Result<i64> {
        Ok(self
            .conn
            .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))?)
    }
}
