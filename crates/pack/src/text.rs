//! Pure text and tag helpers of the importer (no I/O, unit tested).

use crate::kaikki::{Form, Sense, Sound};

/// Form tags that mark table scaffolding, not real forms.
pub const DROPPED_FORM_TAGS: &[&str] = &[
    "table-tags",
    "inflection-template",
    "class",
    "multiword-construction",
    "romanization",
];

/// Sense tags that never become display labels. Everything else is kept
/// (register and usage such as informal, slang, figuratively, archaic,
/// transitive, reflexive, plus dialect markers).
pub const NOISE_SENSE_TAGS: &[&str] = &[
    "form-of",
    "alt-of",
    "in-plural",
    "no-gloss",
    "error-lua-exec",
    "error-unrecognized-form",
];

/// Gender tags: dropped from the labels of nouns (they are in `pos_label`).
pub const GENDER_TAGS: &[&str] = &["masculine", "feminine", "neuter"];

/// A parenthetical starting with one of these words is a usage label, not a
/// collocate ("(of a vessel)", "(especially in the UK)").
pub const COLLOCATE_LABEL_WORDS: &[&str] = &[
    "of",
    "especially",
    "usually",
    "transitive",
    "intransitive",
    "ambitransitive",
    "figuratively",
    "informal",
    "slang",
    "chiefly",
    "mostly",
    "mainly",
    "often",
    "sometimes",
    "also",
    "typically",
    "generally",
    "literally",
    "colloquial",
    "archaic",
    "obsolete",
    "dated",
    "rare",
    "now",
    "used",
    "by",
    "see",
    "e.g.",
    "i.e.",
    "etc.",
    "uncountable",
    "countable",
    "dialectal",
    "us",
    "uk",
    "britain",
    "australia",
    "canada",
    "ireland",
    "in",
    "as",
    "for",
    "when",
    "if",
    "with",
    "from",
    "not",
    "or",
];

/// Largest collocate (in words) accepted by [`collocates`].
pub const MAX_COLLOCATE_WORDS: usize = 6;
/// Longest "domain: " prefix (in words) that [`split_indicator`] moves to labels.
pub const MAX_PREFIX_WORDS: usize = 3;
/// Top-level synonyms kept per entry (thesaurus lists can be huge).
pub const MAX_TOP_SYNONYMS: usize = 30;
/// A `_dis1` winner must beat the runner-up by this factor.
pub const DIS1_RATIO: f64 = 1.5;

/// Split a gloss on `;` and `,` at parenthesis depth 0; items are trimmed,
/// empty ones dropped. A leading "to " is kept.
pub fn split_gloss(gloss: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut cur = String::new();
    for c in gloss.chars() {
        match c {
            '(' => {
                depth += 1;
                cur.push(c);
            }
            ')' => {
                depth = (depth - 1).max(0);
                cur.push(c);
            }
            ';' | ',' if depth == 0 => push_item(&mut out, &mut cur),
            _ => cur.push(c),
        }
    }
    push_item(&mut out, &mut cur);
    out
}

fn push_item(out: &mut Vec<String>, cur: &mut String) {
    let t = cur.trim();
    if !t.is_empty() {
        out.push(t.to_owned());
    }
    cur.clear();
}

/// Remove a leading "(…)" from a gloss: `("employment", "in-house")`. Only
/// when text follows the parenthetical.
pub fn strip_leading_paren(gloss: &str) -> (Option<String>, String) {
    let g = gloss.trim();
    if !g.starts_with('(') {
        return (None, g.to_owned());
    }
    let mut depth = 0i32;
    for (i, c) in g.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    let inner = g[1..i].trim();
                    let rest = g[i + 1..].trim();
                    if rest.is_empty() || inner.is_empty() {
                        return (None, g.to_owned());
                    }
                    return (Some(inner.to_owned()), rest.to_owned());
                }
            }
            _ => {}
        }
    }
    (None, g.to_owned())
}

/// Key of the reverse-gloss index: lowercase item without a leading
/// "to " / "a " / "an " / "the ". `None` for items that cannot be a headword.
pub fn reverse_key(item: &str) -> Option<String> {
    let lower = item.trim().to_lowercase();
    let mut s = lower.as_str();
    for p in ["to ", "a ", "an ", "the "] {
        if let Some(rest) = s.strip_prefix(p) {
            s = rest.trim_start();
            break;
        }
    }
    let s = s.trim();
    if s.is_empty() || s.contains(['(', ')']) || s.split_whitespace().count() > 5 {
        return None;
    }
    Some(s.to_owned())
}

/// Gender of a translation row or French entry from Kaikki tags:
/// masculine → "m", feminine → "f", both → "m/f", neuter → "n"; "plural"
/// adds " pl" ("m pl"), alone it is "pl".
pub fn gender_from_tags<S: AsRef<str>>(tags: &[S]) -> Option<String> {
    let has = |t: &str| tags.iter().any(|x| x.as_ref() == t);
    let base = match (has("masculine"), has("feminine"), has("neuter")) {
        (true, true, _) => Some("m/f"),
        (true, false, _) => Some("m"),
        (false, true, _) => Some("f"),
        (false, false, true) => Some("n"),
        _ => None,
    };
    match (base, has("plural")) {
        (Some(b), true) => Some(format!("{b} pl")),
        (Some(b), false) => Some(b.to_owned()),
        (None, true) => Some("pl".to_owned()),
        (None, false) => None,
    }
}

/// Gender letters from a head expansion such as "maison f (plural maisons)"
/// or "ami m or f": tokens before the first "(".
pub fn gender_from_head(expansion: &str) -> Option<String> {
    let before = expansion.split('(').next().unwrap_or("");
    let (mut m, mut f) = (false, false);
    for tok in before.split_whitespace().skip(1) {
        match tok.trim_matches(',') {
            "m" => m = true,
            "f" => f = true,
            "mf" | "m/f" | "mfbysense" => {
                m = true;
                f = true;
            }
            _ => {}
        }
    }
    match (m, f) {
        (true, true) => Some("m/f".to_owned()),
        (true, false) => Some("m".to_owned()),
        (false, true) => Some("f".to_owned()),
        _ => None,
    }
}

/// `Received-Pronunciation`/`UK` → "BrE", `General-American`/`US` → "AmE".
pub fn accent_of(tag: &str) -> Option<&'static str> {
    match tag {
        "Received-Pronunciation" | "UK" | "RP" => Some("BrE"),
        "General-American" | "US" | "GenAm" => Some("AmE"),
        _ => None,
    }
}

/// One pronunciation of a pack section.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Ipa {
    pub ipa: String,
    pub accents: Vec<String>,
}

/// English IPA: with any BrE/AmE transcription keep only those (accents
/// mapped, BrE first); else the first transcription with its raw tags.
pub fn pick_ipa_en(sounds: &[Sound]) -> Vec<Ipa> {
    let with_ipa: Vec<&Sound> = sounds
        .iter()
        .filter(|s| s.ipa.as_deref().is_some_and(|i| !i.trim().is_empty()))
        .collect();
    let mut out: Vec<Ipa> = Vec::new();
    for s in &with_ipa {
        let mut acc: Vec<String> = Vec::new();
        for want in ["BrE", "AmE"] {
            if s.tags.iter().any(|t| accent_of(t) == Some(want)) {
                acc.push(want.to_owned());
            }
        }
        if acc.is_empty() {
            continue;
        }
        let ipa = s.ipa.clone().unwrap_or_default();
        match out.iter_mut().find(|o| o.ipa == ipa) {
            Some(o) => {
                for a in acc {
                    if !o.accents.contains(&a) {
                        o.accents.push(a);
                    }
                }
                o.accents.sort_by_key(|a| a != "BrE");
            }
            None => out.push(Ipa { ipa, accents: acc }),
        }
    }
    if out.is_empty()
        && let Some(s) = with_ipa.first()
    {
        out.push(Ipa {
            ipa: s.ipa.clone().unwrap_or_default(),
            accents: s.tags.clone(),
        });
    }
    out
}

/// French IPA: every transcription, deduplicated, no accents.
pub fn pick_ipa_fr(sounds: &[Sound]) -> Vec<Ipa> {
    let mut out: Vec<Ipa> = Vec::new();
    for s in sounds {
        if let Some(i) = s.ipa.as_deref().map(str::trim).filter(|i| !i.is_empty())
            && !out.iter().any(|o| o.ipa == i)
        {
            out.push(Ipa {
                ipa: i.to_owned(),
                accents: Vec::new(),
            });
        }
    }
    out
}

/// Real forms of a line: scaffolding rows, "-" and empty forms dropped,
/// duplicates (same form and tags) removed. Returns `(form, tags, from_table)`
/// where `from_table` is true for conjugation/declension rows.
pub fn clean_forms(forms: &[Form]) -> Vec<(String, Vec<String>, bool)> {
    let mut out: Vec<(String, Vec<String>, bool)> = Vec::new();
    for f in forms {
        let form = f.form.trim();
        if form.is_empty()
            || form == "-"
            || f.tags
                .iter()
                .any(|t| DROPPED_FORM_TAGS.contains(&t.as_str()))
        {
            continue;
        }
        if out.iter().any(|o| o.0 == form && o.1 == f.tags) {
            continue;
        }
        out.push((form.to_owned(), f.tags.clone(), f.source.is_some()));
    }
    out
}

/// One displayed form per spelling: the tags of later rows with the same
/// form are merged into the first ("ran" past + "ran" past participle).
pub fn dedupe_display_forms(forms: Vec<(String, Vec<String>)>) -> Vec<(String, Vec<String>)> {
    let mut out: Vec<(String, Vec<String>)> = Vec::new();
    for (form, tags) in forms {
        match out.iter_mut().find(|o| o.0 == form) {
            Some(o) => {
                for t in tags {
                    if !o.1.contains(&t) {
                        o.1.push(t);
                    }
                }
            }
            None => out.push((form, tags)),
        }
    }
    out
}

/// Alternative, dialectal and obsolete forms: indexed, not displayed.
pub fn is_minor_variant(tags: &[String]) -> bool {
    tags.iter()
        .any(|t| matches!(t.as_str(), "alternative" | "dialectal" | "obsolete"))
}

/// Whether a (non-table) verb form is one we display: past, past
/// participle, present participle, third-person singular.
pub fn is_wanted_verb_form(tags: &[String]) -> bool {
    let has = |t: &str| tags.iter().any(|x| x == t);
    has("past") || has("participle") || (has("third-person") && has("singular"))
}

/// One planned section of an English line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SectionPlan {
    pub pos: String,
    pub pos_label: String,
    /// Indices into the line's senses, in original order.
    pub senses: Vec<usize>,
}

/// Display name of a Kaikki part of speech.
pub fn pos_label(pos: &str) -> String {
    match pos {
        "adj" => "adjective",
        "adv" => "adverb",
        "prep" => "preposition",
        "pron" => "pronoun",
        "conj" => "conjunction",
        "intj" => "interjection",
        "det" => "determiner",
        "num" => "numeral",
        "name" => "proper noun",
        "postp" => "postposition",
        "art" => "article",
        "prep_phrase" => "prepositional phrase",
        other => other,
    }
    .replace('_', " ")
}

/// Split an English line's senses into sections (see AGENTS.md "Importer"):
/// verbs by transitive/intransitive tags (both or neither → "verb"), nouns by
/// `in-plural`. Sections are ordered by first appearance.
pub fn plan_sections(pos: &str, senses: &[Sense]) -> Vec<SectionPlan> {
    let key = |s: &Sense| -> (&'static str, &'static str) {
        let has = |t: &str| s.tags.iter().any(|x| x == t);
        match pos {
            "verb" => match (has("transitive"), has("intransitive")) {
                (true, false) => ("transitive_verb", "transitive verb"),
                (false, true) => ("intransitive_verb", "intransitive verb"),
                _ => ("verb", "verb"),
            },
            "noun" if has("in-plural") => ("plural_noun", "plural noun"),
            _ => ("", ""),
        }
    };
    let mut plans: Vec<SectionPlan> = Vec::new();
    for (i, s) in senses.iter().enumerate() {
        let (p, l) = key(s);
        let (p, l) = if p.is_empty() {
            (pos.to_owned(), pos_label(pos))
        } else {
            (p.to_owned(), l.to_owned())
        };
        match plans.iter_mut().find(|x| x.pos == p) {
            Some(x) => x.senses.push(i),
            None => plans.push(SectionPlan {
                pos: p,
                pos_label: l,
                senses: vec![i],
            }),
        }
    }
    plans
}

/// Sense labels: tags minus [`NOISE_SENSE_TAGS`]; on nouns also minus gender
/// tags; the tag that defines a split verb section is dropped too.
pub fn sense_labels(tags: &[String], line_pos: &str, section_pos: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for t in tags {
        let t = t.as_str();
        if NOISE_SENSE_TAGS.contains(&t)
            || (matches!(line_pos, "noun" | "name") && GENDER_TAGS.contains(&t))
            || (t == "transitive" && section_pos == "transitive_verb")
            || (t == "intransitive" && section_pos == "intransitive_verb")
        {
            continue;
        }
        if !out.iter().any(|o| o == t) {
            out.push(t.to_owned());
        }
    }
    join_split_regions(&mut out);
    out
}

/// Kaikki splits some multi-word regions into two tags ("West", "Virginia");
/// put them back together at the position of the first part.
const SPLIT_REGIONS: &[(&str, &str)] = &[
    ("West", "Virginia"),
    ("New", "York"),
    ("New", "England"),
    ("New", "Jersey"),
    ("New", "Zealand"),
    ("New", "Mexico"),
    ("New", "Hampshire"),
    ("North", "Carolina"),
    ("South", "Carolina"),
    ("North", "Dakota"),
    ("South", "Dakota"),
    ("Rhode", "Island"),
    ("South", "Africa"),
    ("Hong", "Kong"),
];

fn join_split_regions(labels: &mut Vec<String>) {
    for (a, b) in SPLIT_REGIONS {
        if let (Some(i), Some(j)) = (
            labels.iter().position(|l| l == a),
            labels.iter().position(|l| l == b),
        ) {
            labels[i] = format!("{a} {b}");
            labels.remove(j);
        }
    }
}

/// Parentheticals that are labels, not collocates: capitalised ("Judaism",
/// "UK"), a lone adverb ("subjectively"), or a cross-reference ("etymology 1").
fn is_label_like(inner: &str, first: &str) -> bool {
    inner.chars().next().is_some_and(char::is_uppercase)
        || (inner.split_whitespace().count() == 1 && first.ends_with("ly"))
        || inner.contains("etymology")
}

/// Words that are never a whole collocate ("(to)", "(in)", "(something)").
const COLLOCATE_STOP_WORDS: &[&str] = &[
    "to",
    "in",
    "on",
    "at",
    "by",
    "for",
    "with",
    "from",
    "into",
    "up",
    "down",
    "out",
    "off",
    "the",
    "a",
    "an",
    "and",
    "something",
    "someone",
    "somebody",
    "one",
    "oneself",
];

/// First words that mark a usage note, not an object ("more commonly",
/// "followed by in").
const COLLOCATE_BAD_STARTS: &[&str] = &[
    "followed",
    "more",
    "usually",
    "especially",
    "of",
    "in",
    "as",
    // Prepositions and adverbs: a modifier, not an object.
    "without",
    "with",
    "for",
    "by",
    "from",
    "into",
    "onto",
    "at",
    "on",
    "to",
    "about",
    "over",
    "under",
    "through",
    "often",
    "typically",
    "chiefly",
    "mainly",
    "also",
    "mostly",
    "generally",
    "sometimes",
    "rarely",
    "not",
    "only",
    "very",
    "quickly",
    "slowly",
];

/// Most words allowed between "To" and the parenthetical.
const MAX_VERB_PHRASE_WORDS: usize = 6;

/// Whether `inner` (the text inside the parentheses) is plausibly the typical
/// object of the verb.
fn is_collocate(inner: &str) -> bool {
    let Some(first) = inner
        .split_whitespace()
        .next()
        .map(|w| w.trim_matches([',', '.']).to_lowercase())
    else {
        return false;
    };
    let words = inner.split_whitespace().count();
    !is_label_like(inner, &first)
        && words <= MAX_COLLOCATE_WORDS
        && !inner.contains(|c: char| c.is_ascii_digit() || matches!(c, ':' | ';' | '(' | ')'))
        && !COLLOCATE_LABEL_WORDS.contains(&first.as_str())
        && !COLLOCATE_BAD_STARTS.contains(&first.as_str())
        && !(words == 1 && COLLOCATE_STOP_WORDS.contains(&first.as_str()))
}

/// The collocate of a verb gloss: the first parenthetical directly after the
/// verb phrase, only when the gloss starts with "To " ("To bear or give birth
/// to (a child)" → ["a child"]). Later parentheticals, glosses of other
/// shapes and usage notes give nothing. Experimental heuristic; the caller
/// only asks for senses of verb-like sections.
pub fn collocates(gloss: &str) -> Vec<String> {
    let gloss = gloss.trim();
    let starts_with_to = gloss
        .get(..3)
        .is_some_and(|p| p.eq_ignore_ascii_case("to "));
    if !starts_with_to {
        return Vec::new();
    }
    let Some(open) = gloss.find('(') else {
        return Vec::new();
    };
    if gloss[..open].split_whitespace().count() > MAX_VERB_PHRASE_WORDS {
        return Vec::new();
    }
    let mut depth = 0usize;
    for (i, c) in gloss[open..].char_indices() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    let inner = gloss[open + 1..open + i].trim();
                    return if is_collocate(inner) {
                        vec![inner.to_owned()]
                    } else {
                        Vec::new()
                    };
                }
            }
            _ => {}
        }
    }
    Vec::new()
}

/// Split a translation's `sense` text: "agriculture: to sort through" →
/// (Some("agriculture"), "to sort through"). Only a short lowercase prefix
/// (at most [`MAX_PREFIX_WORDS`] words) before ": " moves out.
pub fn split_indicator(sense: &str) -> (Option<String>, String) {
    let s = sense.trim();
    if let Some((prefix, rest)) = s.split_once(": ") {
        let prefix = prefix.trim();
        let rest = rest.trim();
        let words = prefix.split_whitespace().count();
        if !prefix.is_empty()
            && !rest.is_empty()
            && words <= MAX_PREFIX_WORDS
            && prefix.chars().next().is_some_and(char::is_lowercase)
        {
            return (Some(prefix.to_owned()), rest.to_owned());
        }
    }
    (None, s.to_owned())
}

/// Index of the sense a top-level translation most likely belongs to, from
/// Kaikki's undocumented `_dis1` scores (one number per sense). The argmax
/// wins only when it is at least [`DIS1_RATIO`] times the runner-up and the
/// score count equals `n_senses`.
pub fn dis1_argmax(scores: &str, n_senses: usize) -> Option<usize> {
    let v: Vec<f64> = scores
        .split_whitespace()
        .map(|x| x.parse::<f64>())
        .collect::<Result<_, _>>()
        .ok()?;
    if v.len() != n_senses || v.is_empty() {
        return None;
    }
    let (mut best, mut second) = (0usize, f64::NEG_INFINITY);
    for i in 1..v.len() {
        if v[i] > v[best] {
            second = v[best];
            best = i;
        } else if v[i] > second {
            second = v[i];
        }
    }
    let top = v[best];
    if top <= 0.0 {
        return None;
    }
    let runner = if second.is_finite() { second } else { 0.0 };
    (top >= DIS1_RATIO * runner && top > runner).then_some(best)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(t: &[&str]) -> Vec<String> {
        t.iter().map(|x| (*x).to_owned()).collect()
    }

    fn sense(tags: &[&str]) -> Sense {
        Sense {
            tags: s(tags),
            ..Sense::default()
        }
    }

    #[test]
    fn splits_gloss_at_depth_zero() {
        assert_eq!(split_gloss("to hurry; to rush"), ["to hurry", "to rush"]);
        assert_eq!(split_gloss("run, running"), ["run", "running"]);
        assert_eq!(
            split_gloss("to cover (a course, or a distance); to go"),
            ["to cover (a course, or a distance)", "to go"]
        );
        assert_eq!(split_gloss(" ; ,x, "), ["x"]);
        assert_eq!(split_gloss("to run"), ["to run"]);
    }

    #[test]
    fn strips_a_leading_parenthetical() {
        assert_eq!(
            strip_leading_paren("(employment) in-house"),
            (Some("employment".into()), "in-house".into())
        );
        assert_eq!(strip_leading_paren("(only)"), (None, "(only)".into()));
        assert_eq!(strip_leading_paren("house"), (None, "house".into()));
    }

    #[test]
    fn reverse_keys() {
        assert_eq!(reverse_key("to run").as_deref(), Some("run"));
        assert_eq!(reverse_key("The Run").as_deref(), Some("run"));
        assert_eq!(reverse_key("an apple").as_deref(), Some("apple"));
        assert_eq!(reverse_key("to cover (a thing)"), None);
    }

    #[test]
    fn gender_mapping() {
        assert_eq!(gender_from_tags(&s(&["masculine"])).as_deref(), Some("m"));
        assert_eq!(gender_from_tags(&s(&["feminine"])).as_deref(), Some("f"));
        assert_eq!(
            gender_from_tags(&s(&["feminine", "masculine"])).as_deref(),
            Some("m/f")
        );
        assert_eq!(
            gender_from_tags(&s(&["masculine", "plural"])).as_deref(),
            Some("m pl")
        );
        assert_eq!(gender_from_tags(&s(&["plural"])).as_deref(), Some("pl"));
        assert_eq!(gender_from_tags(&s(&["neuter"])).as_deref(), Some("n"));
        assert_eq!(gender_from_tags(&s(&["informal"])), None);
        assert_eq!(
            gender_from_head("maison f (plural maisons)").as_deref(),
            Some("f")
        );
        assert_eq!(gender_from_head("ami m or f").as_deref(), Some("m/f"));
        assert_eq!(gender_from_head("courir"), None);
    }

    #[test]
    fn accent_mapping_and_ipa_choice() {
        let sound = |ipa: &str, tags: &[&str]| Sound {
            ipa: Some(ipa.into()),
            tags: s(tags),
            ..Sound::default()
        };
        assert_eq!(accent_of("Received-Pronunciation"), Some("BrE"));
        assert_eq!(accent_of("US"), Some("AmE"));
        assert_eq!(accent_of("Scotland"), None);

        let both = pick_ipa_en(&[
            sound("/ɹʌn/", &["General-American", "Received-Pronunciation"]),
            sound("/ɹʊn/", &["Ireland"]),
        ]);
        assert_eq!(
            both,
            [Ipa {
                ipa: "/ɹʌn/".into(),
                accents: s(&["BrE", "AmE"])
            }]
        );
        let fallback = pick_ipa_en(&[sound("/ɹʊn/", &["Ireland"]), sound("/x/", &[])]);
        assert_eq!(
            fallback,
            [Ipa {
                ipa: "/ɹʊn/".into(),
                accents: s(&["Ireland"])
            }]
        );
        let fr = pick_ipa_fr(&[sound("/a/", &[]), sound("/a/", &[]), sound("/b/", &[])]);
        assert_eq!(fr.len(), 2);
    }

    #[test]
    fn collocate_extraction() {
        // Real glosses.
        assert_eq!(
            collocates("To bear or give birth to (a child)"),
            ["a child"]
        );
        assert_eq!(
            collocates("To emit (fumes, gases, etc.)"),
            ["fumes, gases, etc."]
        );
        assert_eq!(
            collocates("to report on (criminals etc)"),
            ["criminals etc"]
        );
        assert_eq!(
            collocates("To cover (a course or a distance) by running."),
            ["a course or a distance"]
        );
        // Not a "To ..." gloss.
        assert!(collocates("During (a period of time or event)").is_empty());
        assert!(collocates("(especially in the UK) to run").is_empty());
        // Rejected contents.
        assert!(collocates("To set (12 point)").is_empty());
        assert!(collocates("To be (more commonly)").is_empty());
        assert!(collocates("To go (to)").is_empty());
        assert!(collocates("To do (something)").is_empty());
        assert!(collocates("To do (someone)").is_empty());
        assert!(collocates("To lead (followed by in)").is_empty());
        assert!(collocates("To multiply (logic: 1,000 × 1,000²)").is_empty());
        assert!(collocates("To give (usually a gift)").is_empty());
        assert!(collocates("To fit (as a glove)").is_empty());
        assert!(collocates("To act (of a vessel)").is_empty());
        // Only the first parenthetical counts, and it must follow the verb.
        assert!(collocates("To go (of a vessel) over (the sea) fast").is_empty());
        assert!(collocates("To manage (one two three four five six seven)").is_empty());
        assert!(collocates("To run.").is_empty());
        assert!(collocates("To pass (without stopping) through a place").is_empty());
        assert!(collocates("To move (with speed)").is_empty());
        assert!(collocates("To go (into a room)").is_empty());
        assert!(collocates("To work (often at night)").is_empty());
        assert!(collocates("To spread (over a wide area)").is_empty());
        assert!(collocates("To act (subjectively)").is_empty());
        assert!(collocates("To cut a thing in many different ways quickly (a rope)").is_empty());
    }

    #[test]
    fn indicator_domain_prefix() {
        assert_eq!(
            split_indicator("agriculture: to sort through"),
            (Some("agriculture".into()), "to sort through".into())
        );
        // Uppercase start or too long: unchanged.
        assert_eq!(
            split_indicator("Of a vessel: to sail"),
            (None, "Of a vessel: to sail".into())
        );
        assert_eq!(
            split_indicator("a b c d: to x"),
            (None, "a b c d: to x".into())
        );
        assert_eq!(
            split_indicator("to move quickly"),
            (None, "to move quickly".into())
        );
    }

    #[test]
    fn verb_and_noun_section_split() {
        let senses = [
            sense(&["intransitive"]),
            sense(&["transitive"]),
            sense(&[]),
            sense(&["intransitive", "transitive"]),
            sense(&["intransitive"]),
        ];
        let plans = plan_sections("verb", &senses);
        let got: Vec<(&str, &[usize])> = plans
            .iter()
            .map(|p| (p.pos.as_str(), p.senses.as_slice()))
            .collect();
        assert_eq!(
            got,
            [
                ("intransitive_verb", &[0, 4][..]),
                ("transitive_verb", &[1][..]),
                ("verb", &[2, 3][..]),
            ]
        );
        assert_eq!(plans[0].pos_label, "intransitive verb");
        let nouns = plan_sections("noun", &[sense(&[]), sense(&["in-plural"])]);
        assert_eq!(nouns[1].pos, "plural_noun");
        assert_eq!(nouns[1].pos_label, "plural noun");
        assert_eq!(
            plan_sections("adj", &[sense(&[])])[0].pos_label,
            "adjective"
        );
    }

    #[test]
    fn split_regions_are_joined() {
        assert_eq!(
            sense_labels(&s(&["Pennsylvania", "Virginia", "West"]), "noun", "noun"),
            ["Pennsylvania", "West Virginia"]
        );
        assert_eq!(
            sense_labels(&s(&["Virginia"]), "noun", "noun"),
            ["Virginia"]
        );
    }

    #[test]
    fn labels_drop_noise() {
        assert_eq!(
            sense_labels(&s(&["feminine", "colloquial", "form-of"]), "noun", "noun"),
            ["colloquial"]
        );
        assert_eq!(sense_labels(&s(&["feminine"]), "adj", "adj"), ["feminine"]);
        assert_eq!(
            sense_labels(&s(&["transitive", "slang"]), "verb", "transitive_verb"),
            ["slang"]
        );
        assert_eq!(
            sense_labels(&s(&["transitive"]), "verb", "verb"),
            ["transitive"]
        );
    }

    #[test]
    fn dis1_needs_a_clear_winner() {
        assert_eq!(dis1_argmax("8 15 2 2", 4), Some(1));
        assert_eq!(dis1_argmax("1 1 1 0", 4), None); // tie
        assert_eq!(dis1_argmax("25 25 1", 3), None);
        assert_eq!(dis1_argmax("3 2 0", 3), Some(0)); // exactly 1.5x counts
        assert_eq!(dis1_argmax("5 4 0", 3), None);
        assert_eq!(dis1_argmax("8 15 2 2 2 14", 6), None); // "run": 15 vs 14
        assert_eq!(dis1_argmax("0 0 0", 3), None);
        assert_eq!(dis1_argmax("5 0", 3), None); // wrong length
        assert_eq!(dis1_argmax("0 0 4", 3), Some(2));
    }

    #[test]
    fn forms_filtering() {
        let f = |form: &str, tags: &[&str], src: Option<&str>| Form {
            form: form.into(),
            tags: s(tags),
            source: src.map(Into::into),
        };
        let out = clean_forms(&[
            f("ran", &["past"], None),
            f("no-table-tags", &["table-tags"], Some("conjugation")),
            f("-", &["imperative"], Some("conjugation")),
            f("ran", &["past"], None),
            f("run", &["infinitive"], Some("conjugation")),
        ]);
        assert_eq!(out.len(), 2);
        assert!(!out[0].2 && out[1].2);
        let merged = dedupe_display_forms(vec![
            ("ran".into(), s(&["past"])),
            ("run".into(), s(&["participle"])),
            ("ran".into(), s(&["past", "participle"])),
        ]);
        assert_eq!(merged.len(), 2);
        assert_eq!(merged[0], ("ran".to_owned(), s(&["past", "participle"])));
        assert!(is_wanted_verb_form(&s(&["past"])));
        assert!(is_minor_variant(&s(&["alternative", "dialectal"])));
    }
}
