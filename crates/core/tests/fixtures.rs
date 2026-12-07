//! Parser tests against saved live API responses (no network).
//! Refresh fixtures with the commands in CLAUDE.md ("Fixtures").

use qamus_core::Lang;
use qamus_core::source::wikitext::{Block, extract_wikitext, parse_translations};
use qamus_core::source::wiktionary::{parse_definitions, resolve_subpages};

fn fixture(name: &str) -> String {
    let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

#[test]
fn maison_french_noun_and_adjective_with_example_translations() {
    let entries = parse_definitions("maison", &fixture("rest_maison.json")).unwrap();
    // `es` and `other` (Middle French) are not supported languages: dropped.
    assert!(entries.iter().all(|e| e.lang == Lang::Fr));
    let pos: Vec<&str> = entries.iter().map(|e| e.pos.as_str()).collect();
    assert_eq!(pos, ["noun", "adjective"]);
    assert_eq!(entries[0].senses[0].gloss, "house");

    let adj = &entries[1];
    assert_eq!(adj.senses.len(), 3);
    assert_eq!(adj.senses[0].gloss, "homemade");
    let ex = &adj.senses[0].examples[0];
    assert_eq!(ex.text, "une grande tarte maison");
    assert_eq!(ex.translation.as_deref(), Some("a big home-made pie"));
    assert_eq!(adj.senses[2].gloss, "first-rate, top-notch");
}

#[test]
fn run_english_has_subsenses_and_clean_examples() {
    let entries = parse_definitions("run", &fixture("rest_run.json")).unwrap();
    assert!(entries.iter().all(|e| e.lang == Lang::En));
    let verb = entries.iter().find(|e| e.pos == "verb").expect("verb");
    let first = &verb.senses[0];
    assert_eq!(first.gloss, "To move swiftly.");
    assert!(
        first.subsenses[0]
            .gloss
            .starts_with("To move forward quickly upon two feet"),
        "{:?}",
        first.subsenses[0]
    );
    // Examples moved from the aggregating parent to the child they belong to.
    assert!(first.examples.is_empty(), "{:?}", first.examples);
    assert_eq!(
        first.subsenses[0].examples[0].text,
        "Run, and you might still catch the train!"
    );
    // Children are no longer repeated as top-level senses.
    let top: Vec<&str> = verb.senses.iter().map(|s| s.gloss.as_str()).collect();
    assert!(
        !top.contains(&"To go at a fast pace; to move quickly."),
        "{top:?}"
    );
    assert!(top.contains(&"To flow."), "{top:?}");
    assert!(
        top.contains(&"To fuse; to shape; to mould; to cast."),
        "{top:?}"
    );
    assert_eq!(first.subsenses.len(), 16, "{:#?}", first.subsenses);
    // No markup survives anywhere.
    for e in &entries {
        for s in &e.senses {
            assert!(
                !s.gloss.contains('<') && !s.gloss.contains("&amp;"),
                "{}",
                s.gloss
            );
        }
    }
}

#[test]
fn kitab_keeps_msa_only_and_skips_empty_definitions() {
    let entries = parse_definitions("كتاب", &fixture("rest_kitab.json")).unwrap();
    // `arz` and dialects in `other` are excluded.
    assert!(entries.iter().all(|e| e.lang == Lang::Ar));
    assert_eq!(entries.len(), 3);
    let glosses: Vec<&str> = entries[0].senses.iter().map(|s| s.gloss.as_str()).collect();
    assert!(glosses.contains(&"book"), "{glosses:?}");
    assert!(glosses.iter().all(|g| !g.is_empty()));
    assert!(entries[1].senses[0].gloss.starts_with("plural of"));
}

#[test]
fn not_found_body_parses_to_nothing() {
    // The 404 body is an object without language keys.
    assert!(
        parse_definitions("zzqqxx", &fixture("rest_notfound.json"))
            .unwrap()
            .is_empty()
    );
}

#[test]
fn wikitext_missing_page() {
    assert_eq!(
        extract_wikitext(&fixture("wikitext_missing.json")).unwrap(),
        None
    );
}

#[test]
fn water_inline_translation_tables() {
    let text = extract_wikitext(&fixture("wikitext_water.json"))
        .unwrap()
        .unwrap();
    let blocks = parse_translations(&text);
    // The noun table is on the subpage; the verb tables are inline.
    assert!(blocks.contains(&Block::Subpage {
        pos_label: "Noun".into()
    }));
    let groups = resolve_subpages(blocks, &[]);
    let pour = groups
        .iter()
        .find(|g| g.sense.as_deref() == Some("to pour water into the soil surrounding (plants)"))
        .expect("pour group");
    assert_eq!(pour.pos, "verb");
    let words: Vec<(Lang, &str)> = pour
        .translations
        .iter()
        .map(|t| (t.lang, t.word.as_str()))
        .collect();
    assert!(words.contains(&(Lang::Fr, "arroser")), "{words:?}");
    assert!(words.contains(&(Lang::Ar, "سَقَى")), "{words:?}");
    // Old French (`fro`) on a nested line is not French.
    assert!(!words.iter().any(|(_, w)| *w == "arouser"));
    let dilute = groups
        .iter()
        .find(|g| g.see.contains(&"water down".to_string()))
        .expect("trans-top-see");
    assert_eq!(dilute.sense.as_deref(), Some("dilute"));
}

#[test]
fn run_verb_translations_come_from_subpage() {
    let main = extract_wikitext(&fixture("wikitext_run.json"))
        .unwrap()
        .unwrap();
    let sub = extract_wikitext(&fixture("wikitext_run_translations.json"))
        .unwrap()
        .unwrap();
    let main_blocks = parse_translations(&main);
    assert!(main_blocks.contains(&Block::Subpage {
        pos_label: "Verb".into()
    }));

    let groups = resolve_subpages(main_blocks, &parse_translations(&sub));
    let first = groups
        .iter()
        .find(|g| g.pos == "verb")
        .expect("verb groups");
    assert_eq!(first.sense.as_deref(), Some("to move quickly on two feet"));
    let fr: Vec<&str> = first
        .translations
        .iter()
        .filter(|t| t.lang == Lang::Fr)
        .map(|t| t.word.as_str())
        .collect();
    let ar: Vec<&str> = first
        .translations
        .iter()
        .filter(|t| t.lang == Lang::Ar)
        .map(|t| t.word.as_str())
        .collect();
    assert_eq!(fr, ["courir"]);
    assert_eq!(ar, ["رَكَضَ", "جَرَى"]);
    // Kazakh written in Arabic script under an "Arabic:" label must not leak in.
    assert!(
        !groups
            .iter()
            .flat_map(|g| &g.translations)
            .any(|t| t.word == "اعۋ")
    );
}

#[test]
fn house_has_french_and_see_pointers() {
    let text = extract_wikitext(&fixture("wikitext_house.json"))
        .unwrap()
        .unwrap();
    let groups = resolve_subpages(parse_translations(&text), &[]);
    assert!(
        groups
            .iter()
            .flat_map(|g| &g.translations)
            .any(|t| t.lang == Lang::Fr)
    );
    assert!(
        groups
            .iter()
            .any(|g| g.see.contains(&"house music".to_string()))
    );
}
