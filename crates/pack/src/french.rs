//! Pass 1: French lemmas, FR→EN gloss translations and the reverse-gloss index.

use std::collections::HashSet;

use anyhow::Result;

use crate::common::{RevEntry, ReverseIndex, index_and_display_forms};
use crate::db::{Db, NewExample, NewTranslation};
use crate::kaikki::Entry;
use crate::senses::insert_senses;
use crate::text::{
    gender_from_head, gender_from_tags, pick_ipa_fr, pos_label, reverse_key, split_gloss,
    strip_leading_paren,
};

/// Reverse-gloss examples kept per French sense.
const MAX_REVERSE_EXAMPLES: usize = 2;

/// Write one French lemma line. `st.kept` is the caller's business.
pub fn process(db: &Db, e: &Entry, rev: &mut ReverseIndex) -> Result<()> {
    let (hid, ord) = db.head_for_section("fr", &e.word)?;

    // Gender: masculine/feminine sense tags, else the head expansion.
    let gender_tags: Vec<&str> = e
        .senses
        .iter()
        .flat_map(|s| s.tags.iter().map(String::as_str))
        .filter(|t| matches!(*t, "masculine" | "feminine"))
        .collect();
    let line_gender =
        gender_from_tags(&gender_tags).or_else(|| e.head().and_then(gender_from_head));
    let label = if e.pos == "noun" {
        match line_gender.as_deref() {
            Some("m") => "masculine noun".to_owned(),
            Some("f") => "feminine noun".to_owned(),
            _ => "noun".to_owned(),
        }
    } else {
        pos_label(&e.pos)
    };

    db.audio(hid, "fr", &e.sounds)?;
    let forms = index_and_display_forms(db, hid, e)?;
    let section = db.section(
        hid,
        ord,
        &e.pos,
        &label,
        e.etymology_number,
        e.head(),
        &serde_json::to_string(&pick_ipa_fr(&e.sounds))?,
        &serde_json::to_string(&forms)?,
    )?;

    let refs: Vec<_> = e.senses.iter().collect();
    let inserted = insert_senses(db, section, &refs, &e.pos, &e.pos)?;
    let mut group_ord = 0i64;
    for (sense, ins) in e.senses.iter().zip(&inserted) {
        let Some(ins) = ins else { continue };
        let (paren, rest) = strip_leading_paren(&ins.gloss);
        let raw_tags = sense
            .raw_tags
            .iter()
            .filter(|t| !t.is_empty())
            .cloned()
            .collect::<Vec<_>>()
            .join(", ");
        let indicator = ins
            .qualifier
            .clone()
            .or_else(|| (!raw_tags.is_empty()).then_some(raw_tags))
            .or(paren);
        let items = split_gloss(&rest);
        let sense_gender = gender_from_tags(
            &sense
                .tags
                .iter()
                .filter(|t| matches!(t.as_str(), "masculine" | "feminine"))
                .collect::<Vec<_>>(),
        )
        .or_else(|| line_gender.clone());

        let mut first_row = None;
        for (i, item) in items.iter().enumerate() {
            let id = db.translation(&NewTranslation {
                section_id: section,
                sense_id: Some(ins.id),
                group_ord,
                ord: i as i64,
                indicator: indicator.as_deref(),
                target_lang: "en",
                word: item,
                gender: None,
                labels: &ins.labels,
                note: None,
                collocates: None,
                origin: "gloss",
                origin_sense_id: Some(ins.id),
            })?;
            first_row.get_or_insert(id);
        }
        if !items.is_empty() {
            group_ord += 1;
        }

        // Examples: one row serves definition() (sense_id) and, when
        // translated, the group's first row (translation_id).
        for (i, (text, tr)) in ins.examples.iter().enumerate() {
            let attached = first_row.filter(|_| tr.is_some());
            db.example(&NewExample {
                sense_id: Some(ins.id),
                translation_id: attached,
                section_id: section,
                ord: i as i64,
                text,
                text_lang: "fr",
                translation: tr.as_deref(),
                matched: if attached.is_some() {
                    "translation"
                } else {
                    "sense"
                },
            })?;
        }

        // Reverse index.
        let examples: Vec<(String, String)> = ins
            .examples
            .iter()
            .filter_map(|(t, tr)| tr.as_ref().map(|tr| (t.clone(), tr.clone())))
            .take(MAX_REVERSE_EXAMPLES)
            .collect();
        let mut keys = HashSet::new();
        for (i, item) in items.iter().enumerate() {
            let Some(key) = reverse_key(item) else {
                continue;
            };
            if !keys.insert(key.clone()) {
                continue;
            }
            let context = items
                .iter()
                .enumerate()
                .filter(|(j, _)| *j != i)
                .map(|(_, x)| x.clone())
                .collect();
            rev.entry(key).or_default().push(RevEntry {
                word: e.word.clone(),
                pos: e.pos.clone(),
                gender: sense_gender.clone(),
                sense_id: ins.id,
                context,
                labels: ins.labels.clone(),
                examples: examples.clone(),
            });
        }
    }
    Ok(())
}
