use super::testpack;
use super::*;

fn lang(c: &str) -> LangCode {
    c.parse().unwrap()
}

fn first_hit(p: &Pack, q: &str, l: &str) -> Hit {
    p.find(q, Some(&lang(l))).unwrap().remove(0)
}

#[test]
fn find_tiers() {
    let p = testpack::pack();
    let h = p.find("run", None).unwrap();
    assert_eq!(h.len(), 1);
    assert_eq!((h[0].headword_id, h[0].match_kind), (1, MatchKind::Exact));

    let h = p.find("RUN", None).unwrap();
    assert_eq!(
        (h[0].word.as_str(), h[0].match_kind),
        ("run", MatchKind::Lowercased)
    );

    let h = p.find("courír", None).unwrap();
    assert_eq!(h[0].word, "courir");
    assert_eq!(h[0].match_kind, MatchKind::DiacriticsStripped);

    let h = p.find("ran", None).unwrap();
    assert_eq!(
        (h[0].word.as_str(), h[0].match_kind),
        ("run", MatchKind::Inflection)
    );

    assert!(p.find("zzz", None).unwrap().is_empty());
    assert!(p.find("  ", None).unwrap().is_empty());
}

#[test]
fn find_returns_every_language_in_a_tier_and_filters() {
    let p = testpack::pack();
    let h = p.find("course", None).unwrap();
    let langs: Vec<_> = h.iter().map(|h| h.lang.as_str()).collect();
    assert_eq!(langs, ["en", "fr"]);
    assert_eq!(p.find("course", Some(&lang("fr"))).unwrap().len(), 1);
    assert!(p.find("courir", Some(&lang("en"))).unwrap().is_empty());
}

#[test]
fn bilingual_en_fr_groups_and_merges() {
    let p = testpack::pack();
    let hit = first_hit(&p, "run", "en");
    let e = p.bilingual(&hit, &lang("fr")).unwrap().unwrap();
    assert_eq!(e.schema, 2);
    assert_eq!(e.headword, "run");
    assert_eq!(e.pack.name, "en-fr");
    assert_eq!(e.sections.len(), 2);

    let noun = &e.sections[0];
    assert_eq!(noun.pos_label, "noun");
    assert_eq!(noun.senses.len(), 2);
    let g0 = &noun.senses[0];
    assert_eq!(g0.indicator.as_deref(), Some("act of running"));
    assert_eq!(g0.origin, Origin::Table);
    let words: Vec<_> = g0.translations.iter().map(|t| t.word.as_str()).collect();
    assert_eq!(words, ["foulée", "élan"]);
    assert_eq!(g0.translations[0].gender.as_deref(), Some("f"));
    // Display-normalised: grammar/junk/adverb/gender tags gone, hyphens spaced.
    assert_eq!(g0.labels, ["North America", "plural only"]);
    assert_eq!(g0.translations[0].labels, ["plural only"]);
    // Domains: hyphen spaced, case-insensitive dupes and label-equal dropped.
    assert_eq!(g0.domains, ["Natural sciences"]);
    assert_eq!(g0.translations[1].note.as_deref(), Some("in sport"));
    // Sense-attached example (no translation) shows with sense 1.
    assert!(g0.examples.is_empty());
    let g1 = &noun.senses[1];
    assert_eq!(g1.origin, Origin::ReverseGloss);
    assert_eq!(g1.translations[0].word, "course");
    // Placeholder indicator ("Translations") is absent.
    assert_eq!(g1.indicator, None);
    assert_eq!(g1.examples.len(), 1);
    assert_eq!(g1.examples[0].matched, Matched::Translation);

    let verb = &e.sections[1];
    assert_eq!(verb.pos, "transitive_verb");
    assert_eq!(verb.forms.len(), 2);
    assert_eq!(verb.forms[0].form, "ran");
    let v0 = &verb.senses[0];
    // "transitive" comes from the sense and from the translation: deduplicated.
    assert_eq!(v0.labels, ["transitive"]);
    assert_eq!(v0.collocates, ["a distance"]);
    // Only the translated pair attached to the translation: the English-only
    // sense example (id 6 is on a sense) belongs to definition().
    assert_eq!(v0.examples.len(), 1);
    assert_eq!(v0.examples[0].author.as_deref(), Some("alice"));
    assert_eq!(v0.examples[0].tatoeba_id, Some(123));
    assert_eq!(v0.examples[0].translation_author.as_deref(), Some("dora"));
    assert_eq!(v0.examples[0].tatoeba_translation_id, Some(9123));
    assert_eq!(v0.examples[0].source, ExampleSource::Tatoeba);
    let v1 = &verb.senses[1];
    assert_eq!(v1.labels, ["informal", "figurative"]);
    assert_eq!(v1.domains, ["business"]);
    assert_eq!(v1.translations.len(), 2);
    assert_eq!(v1.translations[0].labels, ["figurative"]);

    // Headword-only examples of sections that appear.
    let more: Vec<_> = e.more_examples.iter().map(|x| x.text.as_str()).collect();
    assert_eq!(more, ["It was a long run.", "I run daily."]);

    // Pronunciations: union, deduplicated, accents normalized.
    assert_eq!(e.pronunciations.len(), 2);
    assert_eq!(e.pronunciations[0].ipa, "/ɹʌn/");
    assert_eq!(e.pronunciations[0].accents, ["BrE", "AmE"]);
    assert_eq!(e.pronunciations[1].accents, ["Australia"]);
}

#[test]
fn bilingual_inflection_and_none() {
    let p = testpack::pack();
    let hit = first_hit(&p, "ran", "en");
    let e = p.bilingual(&hit, &lang("fr")).unwrap().unwrap();
    assert_eq!(e.match_kind, MatchKind::Inflection);
    // "course" (en) has no translations: omitted entirely.
    let hit = first_hit(&p, "course", "en");
    assert!(p.bilingual(&hit, &lang("fr")).unwrap().is_none());
    // No target rows for 'de'.
    assert!(
        p.bilingual(&first_hit(&p, "run", "en"), &lang("de"))
            .unwrap()
            .is_none()
    );
}

#[test]
fn bilingual_fr_en_for_courir() {
    let p = testpack::pack();
    let e = p
        .bilingual(&first_hit(&p, "courir", "fr"), &lang("en"))
        .unwrap()
        .unwrap();
    assert_eq!(e.source_lang, lang("fr"));
    assert_eq!(e.target_lang, lang("en"));
    let s = &e.sections[0];
    assert_eq!(s.senses.len(), 2);
    assert_eq!(s.senses[0].translations[0].word, "run");
    assert_eq!(s.senses[0].origin, Origin::Gloss);
    assert_eq!(s.senses[0].labels, ["intransitive"]);
    assert_eq!(s.senses[0].examples[0].text, "Il court vite.");
    assert_eq!(
        s.senses[0].examples[0].translation.as_deref(),
        Some("He runs fast.")
    );
    assert_eq!(s.senses[1].indicator.as_deref(), Some("of liquids"));
    assert_eq!(e.pronunciations[0].ipa, "/ku.ʁiʁ/");
    assert!(e.pronunciations[0].accents.is_empty());
}

#[test]
fn definition_builds_sense_tree() {
    let p = testpack::pack();
    let e = p.definition(&first_hit(&p, "run", "en")).unwrap();
    assert_eq!(e.sections.len(), 2);
    // Grammar notes survive in --def; junk and adverbs do not.
    assert_eq!(
        e.sections[0].senses[0].labels,
        ["countable", "North America"]
    );
    let verb = &e.sections[1];
    assert_eq!(verb.senses.len(), 2);
    let s0 = &verb.senses[0];
    assert_eq!(s0.gloss, "To move swiftly on foot.");
    assert_eq!(s0.labels, ["transitive"]);
    assert_eq!(s0.examples[0].text, "The kids run.");
    let subs: Vec<_> = s0.subsenses.iter().map(|s| s.gloss.as_str()).collect();
    assert_eq!(
        subs,
        [
            "To cover (a distance) by running.",
            "To compete in (a race)."
        ]
    );
    assert_eq!(s0.subsenses[1].domains, ["sports"]);
    assert_eq!(verb.senses[1].qualifier.as_deref(), Some("of a business"));
    assert_eq!(verb.synonyms, ["sprint", "dash", "operate"]);
    assert!(e.sections[0].synonyms.is_empty());
}

#[test]
fn overview_cards_and_order() {
    let p = testpack::pack();
    let hits = p.find("run", None).unwrap();
    let ov = p.overview(&hits, "run", &[lang("en"), lang("fr")]).unwrap();
    let kinds: Vec<_> = ov
        .cards
        .iter()
        .map(|c| match c {
            Card::Definition { .. } => "definition",
            Card::Synonyms { .. } => "synonyms",
            Card::Translation { .. } => "translation",
        })
        .collect();
    assert_eq!(kinds, ["definition", "synonyms", "translation"]);
    let Card::Definition { senses, .. } = &ov.cards[0] else {
        panic!()
    };
    assert_eq!(senses.len(), 2);
    assert_eq!(senses[0].pos_label, "noun");
    let Card::Synonyms { words, .. } = &ov.cards[1] else {
        panic!()
    };
    assert_eq!(words, &["sprint", "dash", "operate"]);
    let Card::Translation {
        target_lang,
        senses,
        ..
    } = &ov.cards[2]
    else {
        panic!()
    };
    assert_eq!(target_lang, &lang("fr"));
    assert_eq!(senses.len(), 2);
    assert_eq!(ov.more, ["--fr", "--def", "--say"], "run has recordings");
}

#[test]
fn schema_mismatch_is_rejected() {
    let conn = testpack::connection();
    conn.execute_batch("PRAGMA user_version = 7").unwrap();
    assert!(matches!(
        Pack::from_connection(conn),
        Err(Error::PackSchema {
            found: 7,
            supported: 1
        })
    ));
    let conn = testpack::connection();
    conn.execute("UPDATE pack_meta SET value = '9' WHERE key = 'schema'", [])
        .unwrap();
    assert!(matches!(
        Pack::from_connection(conn),
        Err(Error::PackSchema { found: 9, .. })
    ));
}

#[test]
fn open_is_read_only() {
    let path = std::env::temp_dir().join(format!("qamus-test-pack-{}.sqlite", std::process::id()));
    let _ = std::fs::remove_file(&path);
    testpack::connection()
        .execute("VACUUM INTO ?1", [path.to_str().unwrap()])
        .unwrap();
    let p = Pack::open(&path).unwrap();
    assert_eq!(p.name(), "en-fr");
    assert_eq!(p.languages().unwrap().len(), 2);
    assert!(p.conn.execute("DELETE FROM headwords", []).is_err());
    drop(p);
    std::fs::remove_file(&path).unwrap();
}

#[test]
fn json_shape() {
    let p = testpack::pack();
    let e = p
        .bilingual(&first_hit(&p, "ran", "en"), &lang("fr"))
        .unwrap()
        .unwrap();
    let v = serde_json::to_value(&e).unwrap();
    assert_eq!(v["match"], "inflection");
    assert!(v.get("match_kind").is_none());
    assert_eq!(v["sections"][0]["senses"][1]["origin"], "reverse_gloss");
    // Empty lists and None are omitted.
    let s = &v["sections"][0]["senses"][1];
    assert!(
        s.get("labels").is_none() && s.get("domains").is_none() && s.get("collocates").is_none()
    );
    assert!(v["sections"][0].get("forms").is_none());
    assert!(s["translations"][0].get("note").is_none());
    assert_eq!(v["sections"][1]["forms"][1]["tags"][1], "participle");

    let ov = p
        .overview(&p.find("run", None).unwrap(), "run", &[lang("fr")])
        .unwrap();
    let v = serde_json::to_value(&ov).unwrap();
    assert_eq!(v["cards"][0]["kind"], "definition");
    assert_eq!(v["cards"][2]["kind"], "translation");
    assert_eq!(v["cards"][2]["target_lang"], "fr");
}

fn pr(ipa: &str, accents: &[&str]) -> Pronunciation {
    Pronunciation {
        ipa: ipa.to_owned(),
        accents: accents.iter().map(|a| (*a).to_owned()).collect(),
    }
}

#[test]
fn pronunciations_one_per_accent_phonemic_first() {
    use super::reduce_pronunciations as red;
    // serendipity: the phonetic AmE variant and the BrE-only duplicate go.
    let out = red(vec![
        pr("/ˌsɛɹ.ənˈdɪp.ɪ.ti/", &["BrE", "AmE"]),
        pr("/ˌsɛɹ.ɛnˈdɪp.ɪ.ti/", &["BrE"]),
        pr("[ˌsɛɹ.ənˈdɪp.ɪ.ɾi]", &["AmE"]),
    ]);
    assert_eq!(out, [pr("/ˌsɛɹ.ənˈdɪp.ɪ.ti/", &["BrE", "AmE"])]);
    // run keeps its single entry.
    assert_eq!(
        red(vec![pr("/ɹʌn/", &["BrE", "AmE"])]),
        [pr("/ɹʌn/", &["BrE", "AmE"])]
    );
    // separate RP and GA both stay; phonetic comes after phonemic.
    let out = red(vec![
        pr("[tɛst]", &["BrE"]),
        pr("/tɛst/", &["BrE"]),
        pr("/tɛst/x", &["AmE"]),
    ]);
    assert_eq!(out, [pr("/tɛst/", &["BrE"]), pr("/tɛst/x", &["AmE"])]);
    // only the new accents of a partly covered entry are kept.
    let out = red(vec![pr("/a/", &["BrE"]), pr("/b/", &["BrE", "AmE"])]);
    assert_eq!(out, [pr("/a/", &["BrE"]), pr("/b/", &["AmE"])]);
}

#[test]
fn pronunciations_untagged_kept_only_without_tagged() {
    use super::reduce_pronunciations as red;
    let m = vec![pr("/mɛ.zɔ̃/", &[]), pr("/mɛ.zõ/", &[])];
    assert_eq!(red(m.clone()), m);
    let many = vec![
        pr("/a/", &[]),
        pr("/b/", &[]),
        pr("/c/", &[]),
        pr("/d/", &[]),
    ];
    assert_eq!(red(many).len(), 3);
    assert_eq!(
        red(vec![pr("/a/", &[]), pr("/b/", &["BrE"])]),
        [pr("/b/", &["BrE"])]
    );
}

fn suggest_pack() -> Pack {
    let conn = testpack::connection();
    conn.execute_batch(
        "INSERT INTO headwords (id, lang, word, word_norm) VALUES
           (10,'fr','élève','eleve'),(11,'en','Runner','runner'),
           (12,'en','running','running'),(13,'fr','courage','courage'),
           (14,'en','runt','runt'),(15,'en','rung','rung'),
           (16,'en','Whou','whou'),(17,'en','house','house'),(18,'en','hour','hour'),
           (19,'fr','maison','maison'),(20,'en','Mouse','mouse'),(21,'en','houses','houses'),
           (22,'en','horse','horse');
         INSERT INTO form_index VALUES ('run',4,'x'),('hou',16,'x'),('hou',18,'x');
         INSERT INTO pos_sections (id, headword_id, ord, pos, pos_label) VALUES
           (90,12,0,'noun','noun'),(91,15,0,'noun','noun'),(92,17,0,'noun','noun'),
           (93,18,0,'noun','noun');
         INSERT INTO examples (id, section_id, ord, text, text_lang, source, matched) VALUES
           (90,90,0,'a','en','tatoeba','headword'),
           (91,91,0,'b','en','tatoeba','headword'),(92,91,1,'c','en','tatoeba','headword'),
           (93,92,0,'d','en','tatoeba','headword'),(94,92,1,'e','en','tatoeba','headword'),
           (95,92,2,'f','en','tatoeba','headword'),
           (96,93,0,'g','en','tatoeba','headword');",
    )
    .unwrap();
    Pack::from_connection(conn).unwrap()
}

fn words(v: &[Suggestion]) -> Vec<(&str, &str, SuggestMatch)> {
    v.iter()
        .map(|s| (s.word.as_str(), s.lang.as_str(), s.matched))
        .collect()
}

#[test]
fn suggest_orders_exact_inflection_then_prefix_by_popularity() {
    let p = suggest_pack();
    let s = p.suggest("run", None, 10).unwrap();
    assert_eq!(
        words(&s),
        vec![
            ("run", "en", SuggestMatch::Exact),
            ("course", "en", SuggestMatch::Inflection),
            // 2 examples, 1 example, none (shortest first), then the capitalised.
            ("rung", "en", SuggestMatch::Prefix),
            ("running", "en", SuggestMatch::Prefix),
            ("runt", "en", SuggestMatch::Prefix),
            ("Runner", "en", SuggestMatch::Prefix),
        ]
    );
    let s = p.suggest("ran", None, 10).unwrap();
    assert_eq!(words(&s), vec![("run", "en", SuggestMatch::Inflection)]);
}

#[test]
fn suggest_demotes_capitalised_inflection_hits_unless_the_query_is_capitalised() {
    let p = suggest_pack();
    // "hou" is a form of Whou (capitalised) and hour: the lowercase lemma stays in the
    // inflection tier, the capitalised one goes after the prefix matches.
    let s = p.suggest("hou", None, 10).unwrap();
    assert_eq!(
        words(&s),
        vec![
            ("hour", "en", SuggestMatch::Inflection),
            ("house", "en", SuggestMatch::Prefix),
            ("houses", "en", SuggestMatch::Prefix),
            ("Whou", "en", SuggestMatch::Inflection),
        ]
    );
    let s = p.suggest("Hou", None, 10).unwrap();
    assert_eq!(s[0].word, "hour");
    assert_eq!(s[1].word, "Whou");
}

#[test]
fn suggest_ignores_case_and_diacritics_and_dedupes() {
    let p = suggest_pack();
    let s = p.suggest("ELE", None, 10).unwrap();
    assert_eq!(words(&s), vec![("élève", "fr", SuggestMatch::Prefix)]);
    // "course" exists in en and fr: each once, never twice.
    let s = p.suggest("course", None, 10).unwrap();
    assert_eq!(s.len(), 2);
    let s = p.suggest("cour", Some(&lang("fr")), 10).unwrap();
    assert_eq!(
        words(&s),
        vec![
            ("courir", "fr", SuggestMatch::Prefix),
            ("course", "fr", SuggestMatch::Prefix),
            ("courage", "fr", SuggestMatch::Prefix),
        ]
    );
}

#[test]
fn suggest_limit_and_empty_prefix() {
    let p = suggest_pack();
    assert_eq!(p.suggest("c", None, 2).unwrap().len(), 2);
    assert_eq!(p.suggest("c", None, 0).unwrap().len(), 1);
    assert!(p.suggest("  ", None, 10).unwrap().is_empty());
    assert!(p.suggest("zzz", None, 10).unwrap().is_empty());
}

#[test]
fn suggest_prefix_query_uses_the_index() {
    let p = suggest_pack();
    let plan: Vec<String> = p
        .conn
        .prepare("EXPLAIN QUERY PLAN SELECT id, word, lang FROM headwords WHERE word_norm > ?1 AND word_norm < ?2 AND (?3 IS NULL OR lang = ?3) ORDER BY length(word), word LIMIT 800")
        .unwrap()
        .query_map(rusqlite::params!["a", "b", None::<String>], |r| {
            r.get::<_, String>(3)
        })
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert!(plan.join(";").contains("headwords_norm"), "{plan:?}");
}

fn fuzzy_words(p: &Pack, q: &str, lang: Option<&str>, limit: usize) -> Vec<String> {
    let l = lang.map(|l| l.parse().unwrap());
    let v = p.fuzzy(q, l.as_ref(), limit).unwrap();
    assert!(v.iter().all(|s| s.matched == SuggestMatch::Fuzzy));
    v.into_iter().map(|s| s.word).collect()
}

#[test]
fn fuzzy_respects_the_distance_bounds() {
    let p = suggest_pack();
    // 4 chars: distance 1 only (insertion, substitution); "horse" is 2 away.
    assert_eq!(fuzzy_words(&p, "hous", None, 10), ["house", "hour"]);
    // 5+ chars: distance 2, nearest first, then popularity, capitals last.
    assert_eq!(
        fuzzy_words(&p, "huose", None, 4),
        ["house", "horse", "houses", "Mouse"]
    );
    // Transposition counts as one edit; typing a capital lifts the demotion.
    assert_eq!(fuzzy_words(&p, "huose", None, 1), ["house"]);
    assert_eq!(fuzzy_words(&p, "Muose", None, 1), ["Mouse"]);
    assert_eq!(fuzzy_words(&p, "maisn", None, 5), ["maison"]);
    assert_eq!(
        fuzzy_words(&p, "maisn", Some("en"), 5),
        Vec::<String>::new()
    );
}

#[test]
fn fuzzy_ignores_case_and_diacritics_and_skips_hits_and_short_keys() {
    let p = suggest_pack();
    assert_eq!(fuzzy_words(&p, "HÓUS", None, 5), ["house", "hour"]);
    // An existing headword is a lookup, not a suggestion.
    assert!(!fuzzy_words(&p, "house", None, 10).contains(&"house".to_string()));
    assert!(fuzzy_words(&p, "mäison", None, 5).is_empty());
    // Under 3 chars: nothing, whatever is near.
    assert!(fuzzy_words(&p, "ru", None, 5).is_empty());
    assert!(fuzzy_words(&p, " h ", None, 5).is_empty());
    assert!(fuzzy_words(&p, "xqzv", None, 5).is_empty());
}

#[test]
fn fuzzy_limit_is_clamped() {
    let p = suggest_pack();
    assert_eq!(p.fuzzy("huose", None, 0).unwrap().len(), 1);
    assert_eq!(p.fuzzy("huose", None, 1000).unwrap().len(), 4);
}

/// Manual timing against the installed pack:
/// `cargo test -p qamus-core --release fuzzy_bench -- --ignored --nocapture`.
#[test]
#[ignore]
fn fuzzy_bench() {
    let path = paths::data_dir().unwrap().join("packs/en-fr.sqlite");
    let p = Pack::open(&path).unwrap();
    for round in 0..2 {
        println!("round {round}");
        for q in [
            "hous",
            "maisn",
            "huose",
            "xqzv",
            "recieve",
            "internationl",
            "cou",
            "abcdefgh",
        ] {
            let t = std::time::Instant::now();
            let v = p.fuzzy(q, None, 5).unwrap();
            println!(
                "{q:14} {:>6.1} ms  {:?}",
                t.elapsed().as_secs_f64() * 1000.0,
                v.iter().map(|s| s.word.as_str()).collect::<Vec<_>>()
            );
        }
    }
}

#[test]
fn audio_rows_become_urls_and_credit() {
    let p = testpack::pack();
    let run = first_hit(&p, "run", "en");
    let a = p.audio(run.headword_id).unwrap();
    assert_eq!(a.len(), 2);
    assert_eq!(a[0].file, "En-us-run.ogg");
    assert_eq!(a[0].accents, ["AmE"]);
    assert_eq!(
        a[0].ogg_url,
        "https://upload.wikimedia.org/wikipedia/commons/c/c1/En-us-run.ogg"
    );
    assert!(a[0].mp3_url.ends_with("/En-us-run.ogg.mp3"));
    assert_eq!(
        a[0].credit_url,
        "https://commons.wikimedia.org/wiki/File:En-us-run.ogg"
    );
    let course = first_hit(&p, "course", "fr");
    let a = p.audio(course.headword_id).unwrap();
    assert_eq!(
        a[0].credit_url,
        "https://commons.wikimedia.org/wiki/File:LL-Q150_%28fra%29-Ana-course.wav"
    );
    // Headwords without rows.
    assert!(
        p.audio(first_hit(&p, "courir", "fr").headword_id)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn audio_reaches_entries_and_the_overview_card() {
    let p = testpack::pack();
    let hit = first_hit(&p, "run", "en");
    assert_eq!(
        p.bilingual(&hit, &lang("fr")).unwrap().unwrap().audio.len(),
        2
    );
    assert_eq!(p.definition(&hit).unwrap().audio.len(), 2);
    let ov = p.overview(&[hit], "run", &[lang("fr")]).unwrap();
    let Card::Definition { audio, .. } = &ov.cards[0] else {
        panic!("definition card first")
    };
    assert_eq!(audio.len(), 2);
    let json = serde_json::to_value(&ov).unwrap();
    assert_eq!(json["cards"][0]["audio"][0]["file"], "En-us-run.ogg");
    // Omitted when empty.
    let hit = first_hit(&p, "courir", "fr");
    let json = serde_json::to_value(p.definition(&hit).unwrap()).unwrap();
    assert!(json.get("audio").is_none());
}

#[test]
fn pack_without_the_audio_table_still_opens() {
    // An old pack: 0001 only (what releases up to 0.1.7 built).
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.execute_batch(include_str!("../../migrations/pack/0001_init.sql"))
        .unwrap();
    conn.execute_batch(
        "INSERT INTO pack_meta VALUES ('name','en-fr'),('schema','1'),('version','x'),('built_at','x'),\
         ('sources','{}'),('license','l'),('attribution','a');
         INSERT INTO languages VALUES ('en','English','English','ltr');
         INSERT INTO headwords (id, lang, word, word_norm) VALUES (1,'en','run','run');
         INSERT INTO pos_sections (id, headword_id, ord, pos, pos_label) VALUES (1,1,0,'noun','noun');",
    )
    .unwrap();
    let p = Pack::from_connection(conn).unwrap();
    assert!(p.audio(1).unwrap().is_empty());
    let hit = first_hit(&p, "run", "en");
    assert!(p.definition(&hit).unwrap().audio.is_empty());
}

#[test]
fn audio_paths_are_validated() {
    let ok = |o: &str| Audio::new("f.ogg".into(), o, "m.mp3", vec![]).is_some();
    assert!(ok("a/b/f.ogg"));
    assert!(!ok(""));
    assert!(!ok("/a/f.ogg"));
    assert!(!ok("a/../f.ogg"));
    assert!(!ok("a/f.ogg?x=1"));
    assert!(!ok("a b/f.ogg"));
    assert!(!ok(&"a".repeat(301)));
}

#[test]
fn overview_hints_say_only_when_there_is_audio() {
    let p = testpack::pack();
    let hit = first_hit(&p, "courir", "fr");
    let ov = p.overview(&[hit], "courir", &[lang("en")]).unwrap();
    assert!(!ov.more.contains(&"--say".to_owned()), "{:?}", ov.more);
}
