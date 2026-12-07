//! Pieces shared by the French and English passes: stats, form-of stubs,
//! forms and the reverse-gloss index.

use std::collections::HashMap;

use anyhow::Result;
use qamus_core::normalize::search_key;

use crate::db::Db;
use crate::kaikki::Entry;
use crate::text::{clean_forms, dedupe_display_forms, is_minor_variant, is_wanted_verb_form};

/// Counters of one input file.
#[derive(Debug, Default, Clone)]
pub struct InputStats {
    pub lang: String,
    pub file: String,
    pub bytes: u64,
    pub read: u64,
    pub kept: u64,
    pub form_of: u64,
    pub malformed: u64,
    pub other_lang: u64,
    pub no_senses: u64,
}

/// A French sense that glosses to some English word.
#[derive(Debug, Clone)]
pub struct RevEntry {
    pub word: String,
    pub pos: String,
    pub gender: Option<String>,
    pub sense_id: i64,
    /// The other items of the French sense's gloss.
    pub context: Vec<String>,
    pub labels: Vec<String>,
    /// `(French text, English translation)`, at most 2.
    pub examples: Vec<(String, String)>,
}

/// Lowercase English gloss item (without "to "/"a "/"an "/"the ") → French senses.
pub type ReverseIndex = HashMap<String, Vec<RevEntry>>;

/// A displayed form.
#[derive(serde::Serialize)]
pub struct FormOut {
    pub form: String,
    pub tags: Vec<String>,
}

/// Record a form-of stub: `(form → lemma)` pairs resolved at the end.
pub fn record_stub(db: &Db, lang: &str, e: &Entry) -> Result<()> {
    let form_norm = search_key(&e.word);
    let tags: Vec<String> = e
        .senses
        .first()
        .map(|s| {
            s.tags
                .iter()
                .filter(|t| !matches!(t.as_str(), "form-of" | "alt-of"))
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    let mut lemmas: Vec<&str> = Vec::new();
    for s in &e.senses {
        for w in s.form_of.iter().chain(&s.alt_of) {
            if let Some(w) = w.word.as_deref().map(str::trim)
                && !w.is_empty()
                && w != e.word
                && !lemmas.contains(&w)
            {
                lemmas.push(w);
            }
        }
    }
    for lemma in lemmas {
        db.stub_form(lang, &form_norm, lemma, &tags)?;
    }
    Ok(())
}

/// Index every real form of a lemma (except the headword's own spelling) and
/// return the forms to display in the section: verbs show past / participles
/// / third person singular, other parts show every non-table form; alternative,
/// dialectal and obsolete spellings are indexed but not displayed.
pub fn index_and_display_forms(db: &Db, headword_id: i64, e: &Entry) -> Result<Vec<FormOut>> {
    let own = search_key(&e.word);
    let cleaned = clean_forms(&e.forms);
    let mut seen: Vec<String> = Vec::new();
    for (form, tags, _) in &cleaned {
        let norm = search_key(form);
        if norm == own || seen.contains(&norm) {
            continue;
        }
        db.form_index(&norm, headword_id, tags)?;
        seen.push(norm);
    }
    let verb = e.pos == "verb";
    let shown = cleaned
        .into_iter()
        .filter(|(_, tags, from_table)| {
            !from_table && !is_minor_variant(tags) && (!verb || is_wanted_verb_form(tags))
        })
        .map(|(form, tags, _)| (form, tags))
        .collect();
    Ok(dedupe_display_forms(shown)
        .into_iter()
        .map(|(form, tags)| FormOut { form, tags })
        .collect())
}
