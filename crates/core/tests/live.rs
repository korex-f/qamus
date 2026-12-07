//! Hits the real Wiktionary API. Ignored by default (CI has no network
//! guarantees and Wikimedia asks for restraint). Run with:
//!     cargo test -p qamus-core --test live -- --ignored

use qamus_core::{
    Cache, Dictionary, Lang, LookupOptions, MatchKind, TranslateOptions, WiktionarySource,
};

#[test]
#[ignore = "network: queries en.wiktionary.org"]
fn live_lookup_and_translate() {
    let mut dict = Dictionary::new(
        Cache::open_in_memory().unwrap(),
        vec![Box::new(WiktionarySource::new())],
    );

    let r = dict
        .lookup("maison", &LookupOptions::default())
        .unwrap()
        .expect("maison exists");
    assert_eq!(r.languages[0].code, Lang::Fr);
    assert!(
        r.languages[0].entries[0]
            .senses
            .iter()
            .any(|s| s.gloss.contains("house"))
    );

    let r = dict
        .lookup("كِتَاب", &LookupOptions::default())
        .unwrap()
        .expect("كتاب exists");
    assert_eq!(r.resolved, "كتاب");
    assert_eq!(r.match_kind, MatchKind::DiacriticsStripped);

    let t = dict
        .translate("run", &TranslateOptions::default())
        .unwrap()
        .expect("run has translations");
    assert!(
        t.groups
            .iter()
            .flat_map(|g| &g.translations)
            .any(|t| t.word == "courir")
    );
}
