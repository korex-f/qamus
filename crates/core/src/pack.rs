//! Read-only access to a data pack (`<data_dir>/packs/<name>.sqlite`) and
//! assembly of structured results from it.
//!
//! The schema is `migrations/pack/0001_init.sql`, exposed as
//! [`PACK_SCHEMA_SQL`] so the importer creates packs with the identical
//! schema. See AGENTS.md ("Pack schema") for the semantics of `origin` and
//! `matched`.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OpenFlags, OptionalExtension, params};

use crate::Error;
use crate::entry::*;
use crate::labels::{self, View};
use crate::model::{JSON_SCHEMA_VERSION, LangCode, MatchKind};
use crate::normalize::{bounded_distance, clean_query, search_key};
use crate::paths;

/// A tiny hand-built pack ("run", "courir", "course") for tests; public
/// with the `test-util` feature so front-ends can test against it.
#[cfg(any(test, feature = "test-util"))]
pub mod testpack;
#[cfg(test)]
mod tests;

/// The pack schema, as SQL: `0001_init.sql` (ends with `PRAGMA user_version = 1`)
/// plus the optional additive tables (`0002_audio.sql`). Optional tables never
/// bump the version; readers check `sqlite_master` for them.
pub const PACK_SCHEMA_SQL: &str = concat!(
    include_str!("../migrations/pack/0001_init.sql"),
    "\n",
    include_str!("../migrations/pack/0002_audio.sql"),
);
/// Schema version this build reads and the importer writes.
pub const PACK_SCHEMA_VERSION: u32 = 1;

/// Cards: first N top-level senses / translation groups in the overview.
const CARD_SENSES: usize = 2;
/// Cards: most synonyms listed.
const CARD_SYNONYMS: usize = 8;
/// Headwords of a prefix range ranked by popularity (the shortest first).
const SUGGEST_CANDIDATES: usize = 800;
/// SQL: 1 when the headword `h` starts with an ASCII capital.
const CAP: &str = "(h.word GLOB '[A-Z]*')";
/// SQL: popularity of headword `h` (its example rows, then its translation
/// rows) as one sortable number; the `h` alias must expose `id`.
const POP: &str = "((SELECT count(*) FROM examples e WHERE e.section_id IN \
    (SELECT id FROM pos_sections WHERE headword_id = h.id)) * 1000 + \
    (SELECT count(*) FROM translations t WHERE t.section_id IN \
    (SELECT id FROM pos_sections WHERE headword_id = h.id)))";

/// Fuzzy matches kept (nearest, lowercase first) before the popularity query.
const FUZZY_CANDIDATES: usize = 300;
/// Fuzzy keys shorter than this (in chars) give nothing.
const FUZZY_MIN_KEY: usize = 3;
/// Most suggestions one call may return.
pub const MAX_SUGGEST: usize = 50;

/// A language declared by a pack.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct LanguageInfo {
    pub code: LangCode,
    pub name: String,
    pub native_name: String,
    /// `ltr` or `rtl`.
    pub direction: String,
}

/// A headword that matched a query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    pub headword_id: i64,
    pub lang: LangCode,
    pub word: String,
    pub match_kind: MatchKind,
}

/// Paths of installed packs: `<data_dir>/packs/*.sqlite`, sorted by name.
pub fn installed() -> Vec<PathBuf> {
    let Some(dir) = paths::packs_dir() else {
        return Vec::new();
    };
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<PathBuf> = rd
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "sqlite") && p.is_file())
        .collect();
    out.sort();
    out
}

/// Languages offered by the installed packs; the built-in table
/// ([`crate::builtin_langs`]) when no pack is installed or readable.
pub fn known_langs() -> Vec<LangCode> {
    let mut out: Vec<LangCode> = Vec::new();
    for path in installed() {
        if let Ok(pack) = Pack::open(&path)
            && let Ok(langs) = pack.languages()
        {
            for l in langs {
                if !out.contains(&l.code) {
                    out.push(l.code);
                }
            }
        }
    }
    if out.is_empty() {
        crate::model::builtin_langs()
    } else {
        out
    }
}

pub struct Pack {
    conn: Connection,
    meta: BTreeMap<String, String>,
    /// The optional `audio` table exists (packs built before audio lack it).
    has_audio: bool,
}

impl Pack {
    /// Open a pack read-only and check its schema version.
    pub fn open(path: &Path) -> Result<Pack, Error> {
        let conn = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        Self::from_connection(conn)
    }

    /// Open every installed pack ([`installed`]).
    pub fn open_all() -> Result<Vec<Pack>, Error> {
        installed().iter().map(|p| Pack::open(p)).collect()
    }

    pub(crate) fn from_connection(conn: Connection) -> Result<Pack, Error> {
        let found: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        let found = u32::try_from(found).unwrap_or(0);
        if found != PACK_SCHEMA_VERSION {
            return Err(Error::PackSchema {
                found,
                supported: PACK_SCHEMA_VERSION,
            });
        }
        let meta: BTreeMap<String, String> = conn
            .prepare("SELECT key, value FROM pack_meta")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<_, _>>()?;
        let declared = meta
            .get("schema")
            .and_then(|s| s.trim().parse::<u32>().ok());
        if declared != Some(PACK_SCHEMA_VERSION) {
            return Err(Error::PackSchema {
                found: declared.unwrap_or(0),
                supported: PACK_SCHEMA_VERSION,
            });
        }
        let has_audio = conn
            .query_row(
                "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'audio'",
                [],
                |_| Ok(()),
            )
            .optional()?
            .is_some();
        Ok(Pack {
            conn,
            meta,
            has_audio,
        })
    }

    /// All `pack_meta` rows.
    pub fn meta(&self) -> &BTreeMap<String, String> {
        &self.meta
    }

    /// Recordings of a headword in `ord` order (empty for a pack without the
    /// optional `audio` table).
    pub fn audio(&self, headword_id: i64) -> Result<Vec<Audio>, Error> {
        if !self.has_audio {
            return Ok(Vec::new());
        }
        let rows = self
            .conn
            .prepare_cached(
                "SELECT file, ogg, mp3, accents FROM audio WHERE headword_id = ?1 ORDER BY ord, id",
            )?
            .query_map([headword_id], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, Option<String>>(3)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        rows.into_iter()
            .map(|(file, ogg, mp3, accents)| {
                Audio::new(file, &ogg, &mp3, parse_json_vec(accents.as_deref())?)
                    .ok_or_else(|| Error::PackData(format!("audio row with a bad path: {ogg}")))
            })
            .collect()
    }

    /// Pack name, e.g. `en-fr` (empty if the pack omits it).
    pub fn name(&self) -> &str {
        self.meta.get("name").map_or("", String::as_str)
    }

    pub fn languages(&self) -> Result<Vec<LanguageInfo>, Error> {
        let rows = self
            .conn
            .prepare_cached(
                "SELECT code, name, native_name, direction FROM languages ORDER BY code",
            )?
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        rows.into_iter()
            .map(|(code, name, native_name, direction)| {
                Ok(LanguageInfo {
                    code: parse_lang(&code)?,
                    name,
                    native_name,
                    direction,
                })
            })
            .collect()
    }

    fn info(&self) -> PackInfo {
        let get = |k: &str| self.meta.get(k).cloned().unwrap_or_default();
        PackInfo {
            name: get("name"),
            version: get("version"),
            attribution: get("attribution"),
        }
    }

    /// Find headwords for a query. Tiers, stopping at the first that yields
    /// hits (every language within a tier): exact word, lowercased word,
    /// `search_key` (diacritic-insensitive) against `word_norm`, then the
    /// inflected-form index.
    pub fn find(&self, query: &str, lang: Option<&LangCode>) -> Result<Vec<Hit>, Error> {
        let exact = clean_query(query);
        if exact.is_empty() {
            return Ok(Vec::new());
        }
        let lower = exact.to_lowercase();
        let key = search_key(&exact);
        let lang = lang.map(LangCode::as_str);

        let mut tiers: Vec<(&str, &str, MatchKind)> = vec![(
            "SELECT id, lang, word FROM headwords WHERE word = ?1 AND (?2 IS NULL OR lang = ?2) ORDER BY lang, id",
            &exact,
            MatchKind::Exact,
        )];
        if lower != exact {
            tiers.push((
                "SELECT id, lang, word FROM headwords WHERE word = ?1 AND (?2 IS NULL OR lang = ?2) ORDER BY lang, id",
                &lower,
                MatchKind::Lowercased,
            ));
        }
        tiers.push((
            "SELECT id, lang, word FROM headwords WHERE word_norm = ?1 AND (?2 IS NULL OR lang = ?2) ORDER BY lang, id",
            &key,
            MatchKind::DiacriticsStripped,
        ));
        tiers.push((
            "SELECT h.id, h.lang, h.word FROM form_index f JOIN headwords h ON h.id = f.headword_id \
             WHERE f.form_norm = ?1 AND (?2 IS NULL OR h.lang = ?2) ORDER BY h.lang, h.id",
            &key,
            MatchKind::Inflection,
        ));

        for (sql, needle, match_kind) in tiers {
            let rows = self
                .conn
                .prepare_cached(sql)?
                .query_map(params![needle, lang], |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                    ))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            if rows.is_empty() {
                continue;
            }
            return rows
                .into_iter()
                .map(|(headword_id, lang, word)| {
                    Ok(Hit {
                        headword_id,
                        lang: parse_lang(&lang)?,
                        word,
                        match_kind,
                    })
                })
                .collect();
        }
        Ok(Vec::new())
    }

    /// Completion candidates for a typed prefix, deduplicated by (word,
    /// lang): exact headwords (`word_norm` equals the key), lemmas whose
    /// inflected form equals the key, then headwords that start with the key,
    /// then capitalised lemmas reached through an inflection. Within a tier
    /// the order is popularity: example rows, then translation rows, then
    /// length (prefix tier). Unless the typed prefix starts with a capital,
    /// capitalised headwords (proper nouns) rank after the others in their
    /// tier. The prefix tier ranks the shortest [`SUGGEST_CANDIDATES`]
    /// headwords of the index range. The key is [`search_key`], so case and
    /// diacritics do not matter. At most `limit` (clamped to 1..=50); an
    /// empty prefix gives none.
    pub fn suggest(
        &self,
        prefix: &str,
        lang: Option<&LangCode>,
        limit: usize,
    ) -> Result<Vec<Suggestion>, Error> {
        let key = search_key(prefix);
        if key.is_empty() {
            return Ok(Vec::new());
        }
        let limit = limit.clamp(1, MAX_SUGGEST);
        let lang = lang.map(LangCode::as_str);
        let upper = format!("{key}\u{10FFFF}");
        // Demote capitalised headwords (proper nouns) unless the user typed a
        // capital.
        let demote = !prefix.trim().starts_with(char::is_uppercase) as i64;
        let tiers: [(String, SuggestMatch); 4] = [
            (
                format!(
                    "SELECT word, lang FROM (SELECT h.id, h.word, h.lang, {CAP} AS cap FROM headwords h \
                     WHERE h.word_norm = ?1 AND (?3 IS NULL OR h.lang = ?3)) h \
                     ORDER BY (cap AND ?5), {POP} DESC, lang, id LIMIT ?4"
                ),
                SuggestMatch::Exact,
            ),
            (
                format!(
                    "SELECT word, lang FROM (SELECT DISTINCT h.id, h.word, h.lang, {CAP} AS cap \
                     FROM form_index f JOIN headwords h ON h.id = f.headword_id \
                     WHERE f.form_norm = ?1 AND (?3 IS NULL OR h.lang = ?3)) h \
                     WHERE NOT (cap AND ?5) ORDER BY {POP} DESC, lang, id LIMIT ?4"
                ),
                SuggestMatch::Inflection,
            ),
            // Two stages: the SUGGEST_CANDIDATES shortest (lowercase first)
            // headwords of the index range, then ranked by popularity.
            (
                format!(
                    "SELECT word, lang FROM (SELECT h.id, h.word, h.lang, {CAP} AS cap FROM headwords h \
                     WHERE h.word_norm > ?1 AND h.word_norm < ?2 AND (?3 IS NULL OR h.lang = ?3) \
                     ORDER BY (cap AND ?5), length(h.word), h.word LIMIT {SUGGEST_CANDIDATES}) h \
                     ORDER BY (cap AND ?5), {POP} DESC, length(word), word LIMIT ?4"
                ),
                SuggestMatch::Prefix,
            ),
            // Capitalised lemmas reached through an inflected form come last.
            (
                format!(
                    "SELECT word, lang FROM (SELECT DISTINCT h.id, h.word, h.lang, {CAP} AS cap \
                     FROM form_index f JOIN headwords h ON h.id = f.headword_id \
                     WHERE f.form_norm = ?1 AND (?3 IS NULL OR h.lang = ?3)) h \
                     WHERE cap AND ?5 ORDER BY {POP} DESC, lang, id LIMIT ?4"
                ),
                SuggestMatch::Inflection,
            ),
        ];
        let mut out: Vec<Suggestion> = Vec::new();
        for (sql, matched) in tiers {
            if out.len() >= limit {
                break;
            }
            let rows = self
                .conn
                .prepare_cached(&sql)?
                .query_map(params![key, upper, lang, (limit + 8) as i64, demote], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            for (word, l) in rows {
                let l = parse_lang(&l)?;
                if out.len() < limit && !out.iter().any(|s| s.word == word && s.lang == l) {
                    out.push(Suggestion {
                        word,
                        lang: l,
                        matched,
                    });
                }
            }
        }
        Ok(out)
    }

    /// Closest spellings to `query` ("did you mean"): headwords whose
    /// `word_norm` is within Damerau-Levenshtein (optimal string alignment,
    /// on chars) distance 1 of the [`search_key`] for keys of 3 to 4 chars,
    /// 2 for 5 or more. Distance 0 is excluded (a hit is a lookup, not a
    /// suggestion). Keys under 3 chars give none. Ranked by distance, then
    /// (capitalised headwords last, unless the query starts with a capital)
    /// popularity as in [`Pack::suggest`], then length, then word. At most
    /// `limit` (clamped to 1..=50), deduplicated by (word, lang).
    ///
    /// Works on schema v1: one scan of the `headwords_norm` index restricted
    /// by `length(word_norm)` (about a third of the rows), the bounded
    /// distance in Rust, then popularity for the best
    /// [`FUZZY_CANDIDATES`] only.
    pub fn fuzzy(
        &self,
        query: &str,
        lang: Option<&LangCode>,
        limit: usize,
    ) -> Result<Vec<Suggestion>, Error> {
        let key = search_key(query);
        let key_chars: Vec<char> = key.chars().collect();
        if key_chars.len() < FUZZY_MIN_KEY {
            return Ok(Vec::new());
        }
        let limit = limit.clamp(1, MAX_SUGGEST);
        let max = if key_chars.len() <= 4 { 1 } else { 2 };
        let (lo, hi) = (
            key_chars.len().saturating_sub(max) as i64,
            (key_chars.len() + max) as i64,
        );
        let lang = lang.map(LangCode::as_str);
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, word_norm FROM headwords \
             WHERE length(word_norm) BETWEEN ?1 AND ?2 AND (?3 IS NULL OR lang = ?3)",
        )?;
        let mut rows = stmt.query(params![lo, hi, lang])?;
        let mut buf: Vec<char> = Vec::new();
        let mut found: Vec<(usize, i64)> = Vec::new(); // (distance, id)
        while let Some(r) = rows.next()? {
            let norm: String = r.get(1)?;
            buf.clear();
            buf.extend(norm.chars());
            if let Some(d) = bounded_distance(&key_chars, &buf, max)
                && d > 0
            {
                found.push((d, r.get(0)?));
            }
        }
        drop(rows);
        if found.is_empty() {
            return Ok(Vec::new());
        }
        found.sort_unstable();
        found.truncate(FUZZY_CANDIDATES);
        let dist: HashMap<i64, usize> = found.iter().map(|&(d, id)| (id, d)).collect();
        let ids = found
            .iter()
            .map(|(_, id)| id.to_string())
            .collect::<Vec<_>>()
            .join(",");
        let demote = !query.trim().starts_with(char::is_uppercase);
        let mut rows = self
            .conn
            .prepare(&format!(
                "SELECT h.id, h.word, h.lang, {CAP}, {POP} FROM headwords h WHERE h.id IN ({ids})"
            ))?
            .query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, bool>(3)?,
                    r.get::<_, i64>(4)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        rows.sort_by(|a, b| {
            (
                dist[&a.0],
                a.3 && demote,
                -a.4,
                a.1.chars().count(),
                &a.1,
                &a.2,
            )
                .cmp(&(
                    dist[&b.0],
                    b.3 && demote,
                    -b.4,
                    b.1.chars().count(),
                    &b.1,
                    &b.2,
                ))
        });
        let mut out: Vec<Suggestion> = Vec::new();
        for (_, word, l, _, _) in rows {
            let l = parse_lang(&l)?;
            if !out.iter().any(|s| s.word == word && s.lang == l) {
                out.push(Suggestion {
                    word,
                    lang: l,
                    matched: SuggestMatch::Fuzzy,
                });
                if out.len() == limit {
                    break;
                }
            }
        }
        Ok(out)
    }

    /// Assemble the Oxford-Hachette-style entry of `hit` towards `target`.
    /// `None` when no section has translations to `target`.
    pub fn bilingual(&self, hit: &Hit, target: &LangCode) -> Result<Option<BilingualEntry>, Error> {
        self.bilingual_for(hit, target, &hit.word)
    }

    fn bilingual_for(
        &self,
        hit: &Hit,
        target: &LangCode,
        query: &str,
    ) -> Result<Option<BilingualEntry>, Error> {
        let sections = self.sections(hit.headword_id)?;
        let mut out = Vec::new();
        let mut more = Vec::new();
        let mut seen_more = HashSet::new();
        for sec in &sections {
            let senses = self.translation_groups(sec.id, target)?;
            if senses.is_empty() {
                continue;
            }
            for ex in self.examples_where(
                "section_id = ?1 AND matched = 'headword' AND translation_id IS NULL AND sense_id IS NULL",
                sec.id,
            )? {
                if seen_more.insert((ex.text.clone(), ex.translation.clone())) {
                    more.push(ex);
                }
            }
            out.push(BilingualSection {
                pos: sec.pos.clone(),
                pos_label: sec.pos_label.clone(),
                forms: parse_json_vec(sec.forms.as_deref())?,
                senses,
            });
        }
        if out.is_empty() {
            return Ok(None);
        }
        Ok(Some(BilingualEntry {
            schema: JSON_SCHEMA_VERSION,
            query: query.to_owned(),
            headword: hit.word.clone(),
            source_lang: hit.lang.clone(),
            target_lang: target.clone(),
            match_kind: hit.match_kind,
            pronunciations: pronunciations(&sections)?,
            audio: self.audio(hit.headword_id)?,
            sections: out,
            more_examples: more,
            pack: self.info(),
        }))
    }

    /// Group a section's translations to `target` by `group_ord`.
    ///
    /// Labels and domains are those of the attached source senses plus the
    /// first row's own labels; each item keeps its own labels too. Collocates
    /// and origin come from the group's first row. Examples are the translated
    /// pairs attached to the group's rows (`translation_id`).
    fn translation_groups(
        &self,
        section_id: i64,
        target: &LangCode,
    ) -> Result<Vec<BilingualSense>, Error> {
        struct Row {
            id: i64,
            sense_id: Option<i64>,
            group_ord: i64,
            indicator: Option<String>,
            word: String,
            gender: Option<String>,
            labels: Option<String>,
            note: Option<String>,
            collocates: Option<String>,
            origin: String,
        }
        let rows = self
            .conn
            .prepare_cached(
                "SELECT id, sense_id, group_ord, indicator, word, gender, labels, note, collocates, origin \
                 FROM translations WHERE section_id = ?1 AND target_lang = ?2 \
                 ORDER BY group_ord, ord, id",
            )?
            .query_map(params![section_id, target.as_str()], |r| {
                Ok(Row {
                    id: r.get(0)?,
                    sense_id: r.get(1)?,
                    group_ord: r.get(2)?,
                    indicator: r.get(3)?,
                    word: r.get(4)?,
                    gender: r.get(5)?,
                    labels: r.get(6)?,
                    note: r.get(7)?,
                    collocates: r.get(8)?,
                    origin: r.get(9)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;

        let mut groups: Vec<Vec<Row>> = Vec::new();
        for row in rows {
            match groups.last_mut() {
                Some(g) if g[0].group_ord == row.group_ord => g.push(row),
                _ => groups.push(vec![row]),
            }
        }

        let mut out = Vec::new();
        for g in groups {
            let first = &g[0];
            let mut labels = Vec::new();
            let mut domains = Vec::new();
            let mut sense_ids = Vec::new();
            for r in &g {
                if let Some(sid) = r.sense_id
                    && !sense_ids.contains(&sid)
                {
                    sense_ids.push(sid);
                    let (l, d) = self.sense_labels(sid)?;
                    extend_unique(&mut labels, l);
                    extend_unique(&mut domains, d);
                }
            }
            extend_unique(&mut labels, parse_json_vec(first.labels.as_deref())?);
            let labels = labels::display(&labels, View::Bilingual);
            let domains = labels::display_domains(&domains, &labels);

            let mut examples = Vec::new();
            let mut seen = HashSet::new();
            let mut push = |list: Vec<ExamplePair>| {
                for ex in list {
                    if seen.insert((ex.text.clone(), ex.translation.clone())) {
                        examples.push(ex);
                    }
                }
            };
            // Only translated pairs, attached through translation_id. Sense
            // examples (matched='sense') are English-only or monolingual and
            // belong to definition(); showing them here would also repeat
            // them under every group that references the same sense.
            for r in &g {
                push(self.examples_where(
                    "translation_id = ?1 AND translation IS NOT NULL AND translation <> ''",
                    r.id,
                )?);
            }

            let translations = g
                .iter()
                .map(|r| {
                    Ok(TranslationItem {
                        word: r.word.clone(),
                        gender: r.gender.clone().filter(|s| !s.is_empty()),
                        labels: labels::display(
                            &parse_json_vec::<String>(r.labels.as_deref())?,
                            View::Bilingual,
                        ),
                        note: r.note.clone().filter(|s| !s.is_empty()),
                    })
                })
                .collect::<Result<Vec<_>, Error>>()?;

            out.push(BilingualSense {
                indicator: labels::indicator(first.indicator.as_deref()),
                labels,
                domains,
                collocates: parse_json_vec(first.collocates.as_deref())?,
                translations,
                examples,
                origin: parse_origin(&first.origin)?,
            });
        }
        Ok(out)
    }

    /// Assemble the monolingual entry of `hit`.
    pub fn definition(&self, hit: &Hit) -> Result<DefinitionEntry, Error> {
        self.definition_for(hit, &hit.word)
    }

    fn definition_for(&self, hit: &Hit, query: &str) -> Result<DefinitionEntry, Error> {
        let sections = self.sections(hit.headword_id)?;
        let mut out = Vec::new();
        for sec in &sections {
            out.push(DefinitionSection {
                pos: sec.pos.clone(),
                pos_label: sec.pos_label.clone(),
                forms: parse_json_vec(sec.forms.as_deref())?,
                senses: self.sense_tree(sec.id)?,
                synonyms: self.synonyms(sec.id, &hit.word)?,
            });
        }
        Ok(DefinitionEntry {
            schema: JSON_SCHEMA_VERSION,
            query: query.to_owned(),
            headword: hit.word.clone(),
            lang: hit.lang.clone(),
            match_kind: hit.match_kind,
            pronunciations: pronunciations(&sections)?,
            audio: self.audio(hit.headword_id)?,
            sections: out,
            source: "pack".to_owned(),
            pack: Some(self.info()),
            provenance: None,
        })
    }

    /// Spotlight-like cards for the hits of `query`: per hit a definition
    /// card, a synonyms card (if any) and one translation card per target
    /// language with translations. `targets` are the languages offered.
    pub fn overview(
        &self,
        hits: &[Hit],
        query: &str,
        targets: &[LangCode],
    ) -> Result<Overview, Error> {
        let mut cards = Vec::new();
        let mut more: Vec<String> = Vec::new();
        let mut any_audio = false;
        for hit in hits {
            let def = self.definition_for(hit, query)?;
            any_audio |= !def.audio.is_empty();
            let senses: Vec<CardSense> = def
                .sections
                .iter()
                .flat_map(|s| {
                    s.senses.iter().map(|x| CardSense {
                        pos_label: s.pos_label.clone(),
                        gloss: x.gloss.clone(),
                        labels: labels::display(&x.labels, View::Card),
                    })
                })
                .take(CARD_SENSES)
                .collect();
            if !senses.is_empty() {
                cards.push(Card::Definition {
                    lang: hit.lang.clone(),
                    headword: hit.word.clone(),
                    pronunciations: def.pronunciations.clone(),
                    audio: def.audio.clone(),
                    senses,
                });
            }
            let mut words = Vec::new();
            for s in &def.sections {
                extend_unique(&mut words, s.synonyms.clone());
            }
            words.truncate(CARD_SYNONYMS);
            if !words.is_empty() {
                cards.push(Card::Synonyms {
                    lang: hit.lang.clone(),
                    words,
                });
            }
            for target in targets.iter().filter(|t| **t != hit.lang) {
                let Some(entry) = self.bilingual_for(hit, target, query)? else {
                    continue;
                };
                let senses: Vec<CardTranslation> = entry
                    .sections
                    .iter()
                    .flat_map(|s| {
                        s.senses.iter().map(|x| CardTranslation {
                            pos_label: s.pos_label.clone(),
                            indicator: x.indicator.clone(),
                            translations: x.translations.clone(),
                        })
                    })
                    .take(CARD_SENSES)
                    .collect();
                cards.push(Card::Translation {
                    source_lang: hit.lang.clone(),
                    target_lang: target.clone(),
                    senses,
                });
                let hint = format!("--{target}");
                if !more.contains(&hint) {
                    more.push(hint);
                }
            }
        }
        if !cards.is_empty() {
            more.push("--def".to_owned());
            if any_audio {
                more.push("--say".to_owned());
            }
        }
        Ok(Overview {
            schema: JSON_SCHEMA_VERSION,
            query: query.to_owned(),
            cards,
            more,
            notice: None,
        })
    }

    // ---- row helpers -----------------------------------------------------

    fn sections(&self, headword_id: i64) -> Result<Vec<SectionRow>, Error> {
        Ok(self
            .conn
            .prepare_cached(
                "SELECT id, pos, pos_label, ipa, forms FROM pos_sections WHERE headword_id = ?1 ORDER BY ord, id",
            )?
            .query_map([headword_id], |r| {
                Ok(SectionRow {
                    id: r.get(0)?,
                    pos: r.get(1)?,
                    pos_label: r.get(2)?,
                    ipa: r.get(3)?,
                    forms: r.get(4)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?)
    }

    fn sense_labels(&self, sense_id: i64) -> Result<(Vec<String>, Vec<String>), Error> {
        let row: Option<(Option<String>, Option<String>)> = self
            .conn
            .prepare_cached("SELECT labels, domains FROM senses WHERE id = ?1")?
            .query_row([sense_id], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?;
        match row {
            Some((l, d)) => Ok((parse_json_vec(l.as_deref())?, parse_json_vec(d.as_deref())?)),
            None => Ok((Vec::new(), Vec::new())),
        }
    }

    /// Examples selected by `clause` (one `?1` parameter), in `ord` order.
    fn examples_where(&self, clause: &str, id: i64) -> Result<Vec<ExamplePair>, Error> {
        let sql = format!(
            "SELECT text, translation, source, matched, author, tatoeba_id, tr_author, tatoeba_tr_id FROM examples WHERE {clause} ORDER BY ord, id"
        );
        let rows = self
            .conn
            .prepare_cached(&sql)?
            .query_map([id], example_row)?
            .collect::<Result<Vec<_>, _>>()?;
        rows.into_iter().map(ExampleRow::into_pair).collect()
    }

    fn sense_tree(&self, section_id: i64) -> Result<Vec<DefinitionSense>, Error> {
        struct S {
            id: i64,
            parent: Option<i64>,
            gloss: String,
            labels: Option<String>,
            domains: Option<String>,
            qualifier: Option<String>,
        }
        let rows = self
            .conn
            .prepare_cached(
                "SELECT id, parent_id, gloss, labels, domains, qualifier FROM senses WHERE section_id = ?1 ORDER BY ord, id",
            )?
            .query_map([section_id], |r| {
                Ok(S {
                    id: r.get(0)?,
                    parent: r.get(1)?,
                    gloss: r.get(2)?,
                    labels: r.get(3)?,
                    domains: r.get(4)?,
                    qualifier: r.get(5)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;

        let mut examples: HashMap<i64, Vec<ExamplePair>> = HashMap::new();
        let ex_rows = self
            .conn
            .prepare_cached(
                "SELECT text, translation, source, matched, author, tatoeba_id, tr_author, tatoeba_tr_id, sense_id FROM examples \
                 WHERE sense_id IN (SELECT id FROM senses WHERE section_id = ?1) ORDER BY ord, id",
            )?
            .query_map([section_id], |r| Ok((example_row(r)?, r.get::<_, i64>(8)?)))?
            .collect::<Result<Vec<_>, _>>()?;
        for (row, sid) in ex_rows {
            examples.entry(sid).or_default().push(row.into_pair()?);
        }

        let ids: HashSet<i64> = rows.iter().map(|s| s.id).collect();
        let mut children: HashMap<i64, Vec<usize>> = HashMap::new();
        let mut roots = Vec::new();
        for (i, s) in rows.iter().enumerate() {
            match s.parent.filter(|p| ids.contains(p) && *p != s.id) {
                Some(p) => children.entry(p).or_default().push(i),
                None => roots.push(i),
            }
        }

        fn build(
            i: usize,
            rows: &[S],
            children: &HashMap<i64, Vec<usize>>,
            examples: &mut HashMap<i64, Vec<ExamplePair>>,
            depth: usize,
        ) -> Result<DefinitionSense, Error> {
            let s = &rows[i];
            let labels = labels::display(
                &parse_json_vec::<String>(s.labels.as_deref())?,
                View::Definition,
            );
            let subsenses = match children.get(&s.id) {
                Some(kids) if depth < 8 => kids
                    .iter()
                    .map(|&k| build(k, rows, children, examples, depth + 1))
                    .collect::<Result<Vec<_>, _>>()?,
                _ => Vec::new(),
            };
            Ok(DefinitionSense {
                gloss: s.gloss.clone(),
                labels: labels.clone(),
                domains: labels::display_domains(
                    &parse_json_vec::<String>(s.domains.as_deref())?,
                    &labels,
                ),
                qualifier: s.qualifier.clone().filter(|q| !q.is_empty()),
                examples: examples.remove(&s.id).unwrap_or_default(),
                subsenses,
            })
        }
        roots
            .into_iter()
            .map(|i| build(i, &rows, &children, &mut examples, 0))
            .collect()
    }

    /// Synonyms of a section, without the headword itself and without
    /// case-insensitive repeats.
    fn synonyms(&self, section_id: i64, headword: &str) -> Result<Vec<String>, Error> {
        let words = self
            .conn
            .prepare_cached("SELECT word FROM synonyms WHERE section_id = ?1 ORDER BY rowid")?
            .query_map([section_id], |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        let own = crate::normalize::search_key(headword);
        let mut seen = std::collections::HashSet::new();
        Ok(words
            .into_iter()
            .filter(|w| crate::normalize::search_key(w) != own && seen.insert(w.to_lowercase()))
            .collect())
    }
}

struct SectionRow {
    id: i64,
    pos: String,
    pos_label: String,
    ipa: Option<String>,
    forms: Option<String>,
}

struct ExampleRow {
    text: String,
    translation: Option<String>,
    source: String,
    matched: String,
    author: Option<String>,
    tatoeba_id: Option<i64>,
    tr_author: Option<String>,
    tatoeba_tr_id: Option<i64>,
}

fn example_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<ExampleRow> {
    Ok(ExampleRow {
        text: r.get(0)?,
        translation: r.get(1)?,
        source: r.get(2)?,
        matched: r.get(3)?,
        author: r.get(4)?,
        tatoeba_id: r.get(5)?,
        tr_author: r.get(6)?,
        tatoeba_tr_id: r.get(7)?,
    })
}

impl ExampleRow {
    fn into_pair(self) -> Result<ExamplePair, Error> {
        Ok(ExamplePair {
            text: self.text,
            translation: self.translation.filter(|s| !s.is_empty()),
            source: match self.source.as_str() {
                "wiktionary" => ExampleSource::Wiktionary,
                "tatoeba" => ExampleSource::Tatoeba,
                other => return Err(Error::PackData(format!("unknown example source '{other}'"))),
            },
            matched: match self.matched.as_str() {
                "sense" => Matched::Sense,
                "translation" => Matched::Translation,
                "headword" => Matched::Headword,
                other => return Err(Error::PackData(format!("unknown matched kind '{other}'"))),
            },
            author: self.author.filter(|s| !s.is_empty()),
            tatoeba_id: self.tatoeba_id,
            translation_author: self.tr_author.filter(|s| !s.is_empty()),
            tatoeba_translation_id: self.tatoeba_tr_id,
        })
    }
}

fn parse_origin(s: &str) -> Result<Origin, Error> {
    match s {
        "table" => Ok(Origin::Table),
        "reverse_gloss" => Ok(Origin::ReverseGloss),
        "gloss" => Ok(Origin::Gloss),
        other => Err(Error::PackData(format!("unknown origin '{other}'"))),
    }
}

fn parse_lang(code: &str) -> Result<LangCode, Error> {
    code.parse()
        .map_err(|e: crate::model::InvalidLangCode| Error::PackData(e.to_string()))
}

fn parse_json_vec<T: serde::de::DeserializeOwned>(json: Option<&str>) -> Result<Vec<T>, Error> {
    match json.map(str::trim).filter(|s| !s.is_empty()) {
        None => Ok(Vec::new()),
        Some(s) => serde_json::from_str(s).map_err(|e| Error::PackData(e.to_string())),
    }
}

fn extend_unique(into: &mut Vec<String>, items: Vec<String>) {
    for item in items {
        if !into.contains(&item) {
            into.push(item);
        }
    }
}

/// `Received-Pronunciation` / `UK` → `BrE`, `General-American` / `US` →
/// `AmE`; anything else is kept as is.
pub(crate) fn normalize_accent(raw: &str) -> String {
    match raw
        .trim()
        .to_ascii_lowercase()
        .replace([' ', '_'], "-")
        .as_str()
    {
        "received-pronunciation" | "rp" | "uk" | "bre" | "british" => "BrE".to_owned(),
        "general-american" | "ga" | "us" | "usa" | "ame" | "american" => "AmE".to_owned(),
        _ => raw.trim().to_owned(),
    }
}

/// Most untagged transcriptions shown when no entry carries an accent.
const MAX_UNTAGGED_IPA: usize = 3;

/// Reduce a deduplicated union of transcriptions to what is worth showing:
/// phonemic `/…/` before phonetic `[…]`; with accent tags, one entry per
/// accent (an entry is kept only for accents not yet covered, and shows only
/// those); without any tagged entry, at most `MAX_UNTAGGED_IPA` untagged ones.
fn reduce_pronunciations(all: Vec<Pronunciation>) -> Vec<Pronunciation> {
    let (mut phonemic, phonetic): (Vec<_>, Vec<_>) = all
        .into_iter()
        .partition(|p| p.ipa.trim_start().starts_with('/'));
    phonemic.extend(phonetic);
    let mut out: Vec<Pronunciation> = Vec::new();
    if phonemic.iter().any(|p| !p.accents.is_empty()) {
        let mut covered: Vec<String> = Vec::new();
        for p in phonemic {
            let new: Vec<String> = p
                .accents
                .into_iter()
                .filter(|a| !covered.contains(a))
                .collect();
            if new.is_empty() {
                continue;
            }
            covered.extend(new.iter().cloned());
            out.push(Pronunciation {
                ipa: p.ipa,
                accents: new,
            });
        }
    } else {
        out = phonemic;
        out.truncate(MAX_UNTAGGED_IPA);
    }
    out
}

/// Union of the sections' transcriptions, deduplicated by IPA, in order,
/// then reduced by `reduce_pronunciations`.
fn pronunciations(sections: &[SectionRow]) -> Result<Vec<Pronunciation>, Error> {
    let mut out: Vec<Pronunciation> = Vec::new();
    for sec in sections {
        for p in parse_json_vec::<Pronunciation>(sec.ipa.as_deref())? {
            let accents: Vec<String> = p.accents.iter().map(|a| normalize_accent(a)).collect();
            match out.iter_mut().find(|o| o.ipa == p.ipa) {
                Some(existing) => extend_unique(&mut existing.accents, accents),
                None => {
                    let mut a = Vec::new();
                    extend_unique(&mut a, accents);
                    out.push(Pronunciation {
                        ipa: p.ipa,
                        accents: a,
                    });
                }
            }
        }
    }
    Ok(reduce_pronunciations(out))
}
