//! Display normalisation of Kaikki tags (presentation only; the pack keeps
//! the raw tags). Applied by the pack reader so every front-end and `--json`
//! shows the same cleaned labels.

/// Where the labels will be shown; decides which grammar tags are dropped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    /// `--def`: grammar notes (countable, ...) belong here, so they stay.
    Definition,
    /// Bilingual entries and overview cards: grammar tags are noise next to
    /// translations, and gender is already shown as gender.
    Bilingual,
    /// Overview cards (same drops as `Bilingual`, but gender tags on English
    /// senses are not an issue there; kept identical for simplicity).
    Card,
}

/// Internal or meaningless tags, dropped in every view. Any tag containing
/// `-of` (form-of, alt-of, ...) is dropped too.
const JUNK: &[&str] = &[
    "by-personal-gender",
    "morpheme",
    "relational",
    "ambitransitive",
    "alternative",
];

/// Qualifier adverbs: without the word they qualify they mean nothing.
const QUALIFIER_ADVERBS: &[&str] = &[
    "usually",
    "often",
    "sometimes",
    "also",
    "especially",
    "broadly",
    "specifically",
    "chiefly",
    "mainly",
    "mostly",
    "generally",
    "occasionally",
];

/// Grammar tags: dropped in bilingual entries and cards, kept in `--def`.
const GRAMMAR: &[&str] = &[
    "countable",
    "uncountable",
    "not-comparable",
    "plural-normally",
    "attributive",
    "singular",
];

/// Gender tags: already rendered as the translation's gender.
const GENDER: &[&str] = &["masculine", "feminine", "neuter"];

fn dropped(tag: &str, view: View) -> bool {
    let t = tag.trim().to_ascii_lowercase();
    t.is_empty()
        || t.contains("-of")
        || JUNK.contains(&t.as_str())
        || QUALIFIER_ADVERBS.contains(&t.as_str())
        || (view != View::Definition
            && (GRAMMAR.contains(&t.as_str()) || GENDER.contains(&t.as_str())))
}

/// Clean `raw` for `view`: drop junk, replace `-` with a space, deduplicate
/// (keeping order and the given case).
pub fn display(raw: &[String], view: View) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for tag in raw {
        if dropped(tag, view) {
            continue;
        }
        let shown = tag.trim().replace('-', " ");
        if !out.contains(&shown) {
            out.push(shown);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &[&str]) -> Vec<String> {
        s.iter().map(|x| (*x).to_owned()).collect()
    }

    #[test]
    fn drops_junk_and_adverbs_everywhere() {
        let raw = v(&[
            "by-personal-gender",
            "morpheme",
            "relational",
            "ambitransitive",
            "alternative",
            "form-of",
            "alt-of",
            "usually",
            "often",
            "broadly",
            "slang",
        ]);
        for view in [View::Definition, View::Bilingual, View::Card] {
            assert_eq!(display(&raw, view), ["slang"]);
        }
    }

    #[test]
    fn grammar_only_dropped_outside_definitions() {
        let raw = v(&["countable", "uncountable", "not-comparable", "informal"]);
        assert_eq!(display(&raw, View::Bilingual), ["informal"]);
        assert_eq!(display(&raw, View::Card), ["informal"]);
        assert_eq!(
            display(&raw, View::Definition),
            ["countable", "uncountable", "not comparable", "informal"]
        );
    }

    #[test]
    fn gender_dropped_in_bilingual() {
        let raw = v(&["feminine", "masculine", "invariable"]);
        assert_eq!(display(&raw, View::Bilingual), ["invariable"]);
    }

    #[test]
    fn hyphens_become_spaces_and_dedupe() {
        let raw = v(&[
            "North-America",
            "North America",
            "plural-only",
            "New-Zealand",
        ]);
        assert_eq!(
            display(&raw, View::Bilingual),
            ["North America", "plural only", "New Zealand"]
        );
    }

    #[test]
    fn keeps_the_rest() {
        let raw = v(&["transitive", "reflexive", "US", "abbreviation", "ellipsis"]);
        assert_eq!(display(&raw, View::Bilingual), raw);
    }
}
