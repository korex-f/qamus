//! Hits the real Wiktionary API. Ignored by default (CI has no network
//! guarantees and Wikimedia asks for restraint). Run with:
//!     cargo test -p qamus-core --test live -- --ignored

use qamus_core::{Cache, Dictionary, LookupOptions, MatchKind, WiktionarySource, default_langs};

#[test]
#[ignore = "network: queries en.wiktionary.org"]
fn live_lookup() {
    let mut dict = Dictionary::new(
        Cache::open_in_memory().unwrap(),
        vec![Box::new(WiktionarySource::new(default_langs()))],
    );

    let r = dict
        .lookup("maison", &LookupOptions::default())
        .unwrap()
        .expect("maison exists");
    assert_eq!(r.languages[0].code.as_str(), "fr");
    assert!(
        r.languages[0].entries[0]
            .senses
            .iter()
            .any(|s| s.gloss.contains("house"))
    );

    // Titles are case-sensitive and "Maison" is itself a page (a surname),
    // so use a word with no capitalized page for the lowercase fallback.
    let r = dict
        .lookup("Courir", &LookupOptions::default())
        .unwrap()
        .expect("Courir falls back to courir");
    assert_eq!(r.resolved, "courir");
    assert_eq!(r.match_kind, MatchKind::Lowercased);

    // Accent-insensitive: the accented query misses, the plain title exists.
    let r = dict
        .lookup("Mâison", &LookupOptions::default())
        .unwrap()
        .expect("Mâison falls back to maison");
    assert_eq!(r.resolved, "maison");
    assert_eq!(r.match_kind, MatchKind::DiacriticsStripped);
}
