//! Pass 2: English lemmas, translation tables (EN→FR) and reverse glosses.

use std::collections::{HashMap, HashSet};

use anyhow::Result;
use qamus_core::normalize::search_key;

use crate::common::{ReverseIndex, index_and_display_forms};
use crate::db::{Db, NewExample, NewTranslation};
use crate::kaikki::{Entry, Translation};
use crate::senses::{Inserted, insert_senses};
use crate::text::{
    MAX_TOP_SYNONYMS, collocates, dis1_argmax, gender_from_tags, pick_ipa_en, plan_sections,
    split_indicator,
};

pub struct Ctx<'a> {
    pub rev: &'a ReverseIndex,
    pub collocates: bool,
}

/// Tags of a translation row that are gender, not labels.
const GENDER_ROW_TAGS: &[&str] = &["masculine", "feminine", "neuter", "plural", "singular"];

struct Sec {
    id: i64,
    pos: String,
    next_group: i64,
    /// word_norm → first translation row of that word in this section.
    rows: HashMap<String, i64>,
}

struct Group<'a> {
    plan: usize,
    sense_idx: Option<usize>,
    text: Option<String>,
    rows: Vec<&'a Translation>,
}

fn is_verb_like(pos: &str) -> bool {
    matches!(pos, "verb" | "transitive_verb" | "intransitive_verb")
}

/// Which of this line's sections a French entry of `fr_pos` belongs to.
pub fn section_for_pos(fr_pos: &str, sections: &[&str]) -> Option<usize> {
    match fr_pos {
        "verb" => sections.iter().position(|p| is_verb_like(p)),
        "noun" => sections.iter().position(|p| *p == "noun"),
        other => sections.iter().position(|p| *p == other),
    }
}

/// A synonym is kept when it is not the headword itself (after `search_key`)
/// and not a case-insensitive repeat.
fn keep_synonym(headword: &str, w: &str, seen: &mut HashSet<String>) -> bool {
    !w.is_empty() && search_key(w) != search_key(headword) && seen.insert(w.to_lowercase())
}

pub fn process(db: &Db, e: &Entry, ctx: &Ctx<'_>) -> Result<()> {
    let plans = plan_sections(&e.pos, &e.senses);
    if plans.is_empty() {
        return Ok(());
    }
    let ipa = serde_json::to_string(&pick_ipa_en(&e.sounds))?;
    let (first_hid, _) = db.head_for_section("en", &e.word)?;
    // head_for_section consumed one ordinal for the first section.
    let forms = serde_json::to_string(&index_and_display_forms(db, first_hid, e)?)?;
    db.audio(first_hid, "en", &e.sounds)?;

    let mut secs: Vec<Sec> = Vec::new();
    let mut plan_of = vec![0usize; e.senses.len()];
    let mut rows: Vec<Option<Inserted>> = (0..e.senses.len()).map(|_| None).collect();
    for (pi, plan) in plans.iter().enumerate() {
        let ord = if pi == 0 {
            0
        } else {
            db.head_for_section("en", &e.word)?.1
        };
        let id = db.section(
            first_hid,
            ord,
            &plan.pos,
            &plan.pos_label,
            e.etymology_number,
            e.head(),
            &ipa,
            &forms,
        )?;
        let refs: Vec<_> = plan.senses.iter().map(|&i| &e.senses[i]).collect();
        let inserted = insert_senses(db, id, &refs, &e.pos, &plan.pos)?;
        for (&i, ins) in plan.senses.iter().zip(inserted) {
            plan_of[i] = pi;
            if let Some(ins) = &ins {
                for (n, (text, _)) in ins.examples.iter().enumerate() {
                    db.example(&NewExample {
                        sense_id: Some(ins.id),
                        translation_id: None,
                        section_id: id,
                        ord: n as i64,
                        text,
                        text_lang: "en",
                        translation: None,
                        matched: "sense",
                    })?;
                }
                let mut seen = HashSet::new();
                for syn in &e.senses[i].synonyms {
                    if let Some(w) = syn.word.as_deref().map(str::trim)
                        && keep_synonym(&e.word, w, &mut seen)
                    {
                        db.synonym(id, Some(ins.id), w)?;
                    }
                }
            }
            rows[i] = ins;
        }
        secs.push(Sec {
            id,
            pos: plan.pos.clone(),
            next_group: 0,
            rows: HashMap::new(),
        });
    }

    // Top-level synonyms go to the first section.
    {
        let mut seen = HashSet::new();
        for syn in e.synonyms.iter().take(MAX_TOP_SYNONYMS) {
            if let Some(w) = syn.word.as_deref().map(str::trim)
                && keep_synonym(&e.word, w, &mut seen)
            {
                db.synonym(secs[0].id, None, w)?;
            }
        }
    }

    table_translations(db, e, ctx, &plan_of, &rows, &mut secs)?;
    reverse_glosses(db, e, ctx, &mut secs)?;
    Ok(())
}

fn add_to_group<'a>(
    groups: &mut Vec<Group<'a>>,
    t: &'a Translation,
    plan: usize,
    sense_idx: Option<usize>,
) {
    let text = t
        .sense
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    match groups
        .iter_mut()
        .find(|g| g.plan == plan && g.sense_idx == sense_idx && g.text == text)
    {
        Some(g) => g.rows.push(t),
        None => groups.push(Group {
            plan,
            sense_idx,
            text,
            rows: vec![t],
        }),
    }
}

fn has_word(t: &Translation) -> bool {
    t.word.as_deref().is_some_and(|w| !w.trim().is_empty())
}

/// French translation rows. A sense-level translation attaches to its sense
/// and section. A top-level one goes to the argmax `_dis1` sense when that
/// wins clearly (see `dis1_argmax`), else to the first section with no sense.
/// Groups: per section by (sense, `sense` text); unattached groups (generic
/// equivalents) first, then by sense order, then first appearance.
fn table_translations<'a>(
    db: &Db,
    e: &'a Entry,
    ctx: &Ctx<'_>,
    plan_of: &[usize],
    rows: &[Option<Inserted>],
    secs: &mut [Sec],
) -> Result<()> {
    let mut groups: Vec<Group<'a>> = Vec::new();
    for (i, s) in e.senses.iter().enumerate() {
        for t in s
            .translations
            .iter()
            .filter(|t| t.is_lang("fr") && has_word(t))
        {
            add_to_group(&mut groups, t, plan_of[i], Some(i));
        }
    }
    for t in e
        .translations
        .iter()
        .filter(|t| t.is_lang("fr") && has_word(t))
    {
        let idx = t
            .dis1
            .as_deref()
            .and_then(|d| dis1_argmax(d, e.senses.len()));
        match idx {
            Some(i) => add_to_group(&mut groups, t, plan_of[i], Some(i)),
            None => add_to_group(&mut groups, t, 0, None),
        }
    }
    groups.sort_by_key(|g| (g.plan, g.sense_idx.map_or(0, |i| i + 1)));

    for g in groups {
        let sec = &mut secs[g.plan];
        let sense = g.sense_idx.and_then(|i| rows[i].as_ref());
        let (prefix, indicator) = match &g.text {
            Some(t) => {
                let (p, rest) = split_indicator(t);
                (p, Some(rest).filter(|r| !r.is_empty()))
            }
            None => (None, None),
        };
        let colloc: Option<Vec<String>> = (ctx.collocates && is_verb_like(&sec.pos))
            .then(|| sense.map(|s| collocates(&s.gloss)))
            .flatten();
        let group_ord = sec.next_group;
        sec.next_group += 1;
        let mut seen: Vec<&str> = Vec::new();
        let mut ord = 0i64;
        for t in &g.rows {
            let word = t.word.as_deref().unwrap_or_default().trim();
            if seen.contains(&word) {
                continue;
            }
            seen.push(word);
            let gender = gender_from_tags(&t.tags);
            let mut labels: Vec<String> = Vec::new();
            if ord == 0
                && let Some(p) = &prefix
            {
                labels.push(p.clone());
            }
            for tag in &t.tags {
                if !GENDER_ROW_TAGS.contains(&tag.as_str()) && !labels.contains(tag) {
                    labels.push(tag.clone());
                }
            }
            let note = t.note.as_deref().map(str::trim).filter(|n| !n.is_empty());
            let id = db.translation(&NewTranslation {
                section_id: sec.id,
                sense_id: sense.map(|s| s.id),
                group_ord,
                ord,
                indicator: indicator.as_deref(),
                target_lang: "fr",
                word,
                gender: gender.as_deref(),
                labels: &labels,
                note,
                collocates: colloc.as_deref(),
                origin: "table",
                origin_sense_id: None,
            })?;
            sec.rows.entry(search_key(word)).or_insert(id);
            ord += 1;
        }
    }
    Ok(())
}

/// Reverse glosses: French senses whose English gloss item equals this
/// headword (exact match, lowercase, "to"/"a"/"an"/"the" stripped).
fn reverse_glosses(db: &Db, e: &Entry, ctx: &Ctx<'_>, secs: &mut [Sec]) -> Result<()> {
    let Some(entries) = ctx.rev.get(&e.word.to_lowercase()) else {
        return Ok(());
    };
    let positions: Vec<String> = secs.iter().map(|s| s.pos.clone()).collect();
    let positions: Vec<&str> = positions.iter().map(String::as_str).collect();
    let mut ex_ord: HashMap<i64, i64> = HashMap::new();
    let mut seen_ex: HashSet<(i64, &str)> = HashSet::new();
    for r in entries {
        let Some(si) = section_for_pos(&r.pos, &positions) else {
            continue;
        };
        let sec = &mut secs[si];
        let norm = search_key(&r.word);
        let row = match sec.rows.get(&norm) {
            Some(&id) => id,
            None => {
                let indicator = (!r.context.is_empty()).then(|| r.context.join(", "));
                let group_ord = sec.next_group;
                sec.next_group += 1;
                let id = db.translation(&NewTranslation {
                    section_id: sec.id,
                    sense_id: None,
                    group_ord,
                    ord: 0,
                    indicator: indicator.as_deref(),
                    target_lang: "fr",
                    word: &r.word,
                    gender: r.gender.as_deref(),
                    labels: &r.labels,
                    note: None,
                    collocates: None,
                    origin: "reverse_gloss",
                    origin_sense_id: Some(r.sense_id),
                })?;
                sec.rows.insert(norm, id);
                id
            }
        };
        for (fr, en) in &r.examples {
            if !seen_ex.insert((row, en.as_str())) {
                continue;
            }
            let ord = ex_ord.entry(row).or_insert(0);
            db.example(&NewExample {
                sense_id: None,
                translation_id: Some(row),
                section_id: sec.id,
                ord: *ord,
                text: en,
                text_lang: "en",
                translation: Some(fr),
                matched: "translation",
            })?;
            *ord += 1;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn french_pos_picks_the_english_section() {
        let secs = ["noun", "transitive_verb", "verb"];
        assert_eq!(section_for_pos("verb", &secs), Some(1));
        assert_eq!(section_for_pos("noun", &secs), Some(0));
        assert_eq!(section_for_pos("adj", &secs), None);
        assert_eq!(section_for_pos("adj", &["adj"]), Some(0));
        assert_eq!(section_for_pos("noun", &["plural_noun"]), None);
    }
}
