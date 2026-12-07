//! Parser tests against saved live API responses (no network).
//! Refresh fixtures with the commands in CLAUDE.md ("Fixtures").

use qamus_core::LangCode;
use qamus_core::source::wiktionary::parse_definitions;

fn lang(code: &str) -> LangCode {
    code.parse().unwrap()
}

fn en_fr() -> Vec<LangCode> {
    vec![lang("en"), lang("fr")]
}

fn fixture(name: &str) -> String {
    let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

#[test]
fn maison_french_noun_and_adjective_with_example_translations() {
    let entries = parse_definitions("maison", &fixture("rest_maison.json"), &en_fr()).unwrap();
    // `es` and `other` (Middle French) were not requested: dropped.
    assert!(entries.iter().all(|e| e.lang == lang("fr")));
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
    let entries = parse_definitions("run", &fixture("rest_run.json"), &en_fr()).unwrap();
    assert!(entries.iter().all(|e| e.lang == lang("en")));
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
fn not_found_body_parses_to_nothing() {
    // The 404 body is an object without language keys.
    assert!(
        parse_definitions("zzqqxx", &fixture("rest_notfound.json"), &en_fr())
            .unwrap()
            .is_empty()
    );
}

#[test]
fn only_requested_languages_are_read() {
    let json = fixture("rest_maison.json");
    let fr = parse_definitions("maison", &json, &[lang("fr")]).unwrap();
    assert!(!fr.is_empty() && fr.iter().all(|e| e.lang == lang("fr")));
    // Spanish is present in the fixture but only read when asked for.
    let es = parse_definitions("maison", &json, &[lang("es")]).unwrap();
    assert!(es.iter().all(|e| e.lang == lang("es")));
    assert!(
        parse_definitions("maison", &json, &[lang("de")])
            .unwrap()
            .is_empty()
    );
    assert!(parse_definitions("maison", &json, &[]).unwrap().is_empty());
}
