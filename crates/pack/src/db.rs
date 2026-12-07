//! SQLite writer: the pack schema plus batched inserts.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;

use anyhow::{Context, Result};
use rusqlite::{Connection, params};

/// Commit every this many input lines.
pub const COMMIT_EVERY: usize = 5_000;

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
        conn.execute_batch("PRAGMA journal_mode=OFF; PRAGMA synchronous=OFF;")?;
        conn.execute_batch(qamus_core::PACK_SCHEMA_SQL)?;
        conn.execute_batch(
            "CREATE TEMP TABLE stub_forms (lang TEXT NOT NULL, form_norm TEXT NOT NULL, lemma TEXT NOT NULL, tags TEXT);",
        )?;
        conn.execute_batch("BEGIN")?;
        Ok(Db {
            conn,
            heads: RefCell::new(HashMap::new()),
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
