//! Sense insertion shared by both languages: gloss tree, labels, domains.

use std::collections::HashMap;

use anyhow::Result;

use crate::db::Db;
use crate::kaikki::Sense;
use crate::text::sense_labels;

/// Non-quotation examples kept per sense.
pub const MAX_EXAMPLES: usize = 3;

/// A sense written to the database, with what the callers need next.
pub struct Inserted {
    pub id: i64,
    pub gloss: String,
    pub labels: Vec<String>,
    pub qualifier: Option<String>,
    pub raw_tags: Vec<String>,
    /// `(text, translation)` of up to [`MAX_EXAMPLES`] non-quotation examples.
    pub examples: Vec<(String, Option<String>)>,
}

/// Insert the senses of one section in order. Senses without a gloss are
/// skipped (`None` at their position). A sense whose gloss path
/// (`glosses[..n-1]`) extends the path of an earlier sense hangs below it;
/// where Kaikki gives only the parent text inside the child's `glosses` (the
/// common case: "To move swiftly." above "To go at a fast pace"), a parent
/// sense is synthesized once per section so the tree exists.
pub fn insert_senses(
    db: &Db,
    section_id: i64,
    senses: &[&Sense],
    line_pos: &str,
    section_pos: &str,
) -> Result<Vec<Option<Inserted>>> {
    let mut paths: HashMap<String, i64> = HashMap::new();
    let mut ord = 0i64;
    let mut out = Vec::with_capacity(senses.len());
    for s in senses {
        let Some(gloss) = s.gloss() else {
            out.push(None);
            continue;
        };
        let n = s.glosses.len();
        let mut parent: Option<i64> = None;
        let mut path = String::new();
        for g in &s.glosses[..n - 1] {
            let g = g.trim();
            if g.is_empty() {
                continue;
            }
            path.push_str(g);
            path.push('\u{1f}');
            parent = Some(match paths.get(&path) {
                Some(&id) => id,
                None => {
                    let id = db.sense(section_id, parent, ord, g, &[], &[], None, None)?;
                    ord += 1;
                    paths.insert(path.clone(), id);
                    id
                }
            });
        }
        let labels = sense_labels(&s.tags, line_pos, section_pos);
        let qualifier = s
            .qualifier
            .as_deref()
            .map(str::trim)
            .filter(|q| !q.is_empty());
        let id = db.sense(
            section_id,
            parent,
            ord,
            gloss,
            &labels,
            &s.topics,
            qualifier,
            s.id.as_deref(),
        )?;
        ord += 1;
        path.push_str(gloss);
        path.push('\u{1f}');
        paths.entry(path).or_insert(id);
        let examples = s
            .examples
            .iter()
            .filter(|e| !e.is_quotation() && !e.text.trim().is_empty())
            .take(MAX_EXAMPLES)
            .map(|e| (e.text.trim().to_owned(), e.translated().map(str::to_owned)))
            .collect();
        out.push(Some(Inserted {
            id,
            gloss: gloss.to_owned(),
            labels,
            qualifier: qualifier.map(str::to_owned),
            raw_tags: s.raw_tags.clone(),
            examples,
        }));
    }
    Ok(out)
}
