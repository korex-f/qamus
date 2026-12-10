//! End-to-end: build a pack from the trimmed real Kaikki fixtures and read
//! it back with `qamus_core::Pack`.

use std::path::{Path, PathBuf};

use qamus_core::{LangCode, MatchKind, Origin, Pack};
use qamus_pack::{BuildOptions, Stats, build};

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

fn lang(c: &str) -> LangCode {
    c.parse().unwrap()
}

struct Built {
    pack: Pack,
    stats: Stats,
    path: PathBuf,
}

impl Drop for Built {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

fn built(tag: &str, collocates: bool) -> Built {
    built_with(tag, collocates, None)
}

fn built_with(tag: &str, collocates: bool, tatoeba: Option<PathBuf>) -> Built {
    built_full(tag, collocates, tatoeba, true)
}

fn built_full(tag: &str, collocates: bool, tatoeba: Option<PathBuf>, full: bool) -> Built {
    let path = std::env::temp_dir().join(format!(
        "qamus-pack-test-{}-{tag}.sqlite",
        std::process::id()
    ));
    let stats = build(&BuildOptions {
        en: fixtures().join("en.jsonl"),
        fr: fixtures().join("fr.jsonl"),
        out: path.clone(),
        name: "en-fr".into(),
        version: "2026-10-01".into(),
        collocates,
        limit: None,
        tatoeba_dir: tatoeba,
        tatoeba_date: "2026-12-05".into(),
        // The fixture is tiny: every word would exceed 1%, so disable the cutoff.
        tatoeba_max_df: 1.0,
        full,
    })
    .unwrap();
    Built {
        pack: Pack::open(&path).unwrap(),
        stats,
        path,
    }
}

fn hit(p: &Pack, q: &str, l: &str) -> qamus_core::Hit {
    p.find(q, Some(&lang(l))).unwrap().remove(0)
}

#[test]
fn stats_and_meta() {
    let b = built("meta", true);
    assert_eq!(b.stats.inputs.len(), 2);
    assert_eq!(b.stats.inputs[1].form_of, 2);
    assert_eq!(b.stats.inputs[1].malformed, 0);
    let m = b.pack.meta();
    assert_eq!(m["name"], "en-fr");
    assert_eq!(m["schema"], "1");
    assert_eq!(m["version"], "2026-10-01");
    assert_eq!(m["license"], "CC BY-SA 4.0");
    assert!(m["attribution"].contains("Ylonen"));
    assert!(m["sources"].contains("en.jsonl"));
    assert!(m["built_at"].ends_with('Z'));
    let langs = b.pack.languages().unwrap();
    assert_eq!(langs.len(), 2);
    assert_eq!(langs[1].native_name, "Français");
}

#[test]
fn run_en_fr() {
    let b = built("run", true);
    let p = &b.pack;
    let e = p
        .bilingual(&hit(p, "run", "en"), &lang("fr"))
        .unwrap()
        .unwrap();
    let pos: Vec<&str> = e.sections.iter().map(|s| s.pos.as_str()).collect();
    assert!(pos.iter().any(|p| p.ends_with("verb")), "sections: {pos:?}");
    assert!(pos.contains(&"noun"), "sections: {pos:?}");

    // courir: a top-level translation. Its _dis1 scores ("... 15 14 ...")
    // have no clear winner, so it lands in the line's first verb section.
    let courir = e
        .sections
        .iter()
        .flat_map(|s| &s.senses)
        .find(|g| g.translations.iter().any(|t| t.word == "courir"))
        .expect("courir");
    assert_eq!(courir.origin, Origin::Table);
    assert_eq!(
        courir.indicator.as_deref(),
        Some("to move quickly on two feet")
    );
    // Sense-attached translations keep their sense's labels.
    let griller = e
        .sections
        .iter()
        .flat_map(|s| &s.senses)
        .find(|g| g.translations.iter().any(|t| t.word == "griller"))
        .unwrap();
    assert!(griller.labels.contains(&"figuratively".to_owned()));

    // passer ("to run" in French) arrives as a reverse gloss with its
    // example, swapped for EN->FR display: English text, French translation.
    let passer = e
        .sections
        .iter()
        .flat_map(|s| &s.senses)
        .find(|g| g.translations.iter().any(|t| t.word == "passer"))
        .expect("passer");
    assert_eq!(passer.origin, Origin::ReverseGloss);
    assert_eq!(passer.examples[0].text, "The train runs every 20 minutes.");
    assert_eq!(
        passer.examples[0].translation.as_deref(),
        Some("Le train passe toutes les vingt minutes.")
    );

    // course f, noun section.
    let noun = e.sections.iter().find(|s| s.pos == "noun").unwrap();
    let course = noun
        .senses
        .iter()
        .flat_map(|g| &g.translations)
        .find(|t| t.word == "course")
        .unwrap();
    assert_eq!(course.gender.as_deref(), Some("f"));
    let genders: Vec<_> = e
        .sections
        .iter()
        .flat_map(|s| &s.senses)
        .flat_map(|g| &g.translations)
        .filter_map(|t| t.gender.as_deref())
        .collect();
    assert!(genders.contains(&"m") && genders.contains(&"f"));
    assert!(
        genders
            .iter()
            .all(|g| ["m", "f", "m/f", "n"].contains(g) || g.ends_with("pl"))
    );

    // Pronunciations carry BrE/AmE.
    let ipa = e.pronunciations.iter().find(|p| p.ipa == "/ɹʌn/").unwrap();
    assert!(ipa.accents.contains(&"BrE".to_owned()) && ipa.accents.contains(&"AmE".to_owned()));
    assert_eq!(
        e.pronunciations.len(),
        1,
        "only BrE/AmE transcriptions are kept"
    );

    // Verb forms: "ran" is past.
    let verb = e.sections.iter().find(|s| s.pos.ends_with("verb")).unwrap();
    assert!(
        verb.forms
            .iter()
            .any(|f| f.form == "ran" && f.tags.contains(&"past".to_owned()))
    );
    assert!(!verb.forms.iter().any(|f| f.form == "runnest"));

    assert!(
        verb.forms
            .iter()
            .any(|f| f.form == "run" && f.tags.contains(&"participle".to_owned()))
    );

    // Every example in a bilingual entry is a translated pair.
    assert!(
        e.sections
            .iter()
            .flat_map(|s| &s.senses)
            .flat_map(|g| &g.examples)
            .all(|x| x.translation.is_some())
    );
    // "To pass (without stopping)": the parenthetical is a modifier, not a collocate.
    assert!(griller.collocates.is_empty());
}

#[test]
fn no_quotations_and_no_self_synonyms() {
    let b = built("quot", true);
    let p = &b.pack;
    let d = p.definition(&hit(p, "run", "en")).unwrap();
    fn texts(s: &qamus_core::DefinitionSense, out: &mut Vec<String>) {
        out.extend(s.examples.iter().map(|e| e.text.clone()));
        s.subsenses.iter().for_each(|x| texts(x, out));
    }
    let mut all = Vec::new();
    for sec in &d.sections {
        sec.senses.iter().for_each(|s| texts(s, &mut all));
        assert!(
            !sec.synonyms.iter().any(|w| w.eq_ignore_ascii_case("run")),
            "{:?}",
            sec.synonyms
        );
    }
    assert!(!all.is_empty());
    assert!(
        all.iter().all(|t| !t.starts_with("[…]")
            && !t.starts_with("[...]")
            && !t.contains("18th of January")
            && !t.contains('\n')),
        "{all:?}"
    );
}

#[test]
fn run_definition_has_subsenses() {
    let b = built("def", true);
    let p = &b.pack;
    let d = p.definition(&hit(p, "run", "en")).unwrap();
    assert!(d.sections.len() >= 3);
    let verb = d
        .sections
        .iter()
        .find(|s| s.pos == "intransitive_verb")
        .unwrap();
    assert!(verb.senses.iter().any(|s| !s.subsenses.is_empty()));
    // English-only sense examples live here.
    fn has_example(s: &qamus_core::DefinitionSense) -> bool {
        !s.examples.is_empty() || s.subsenses.iter().any(has_example)
    }
    assert!(verb.senses.iter().any(has_example));
    assert!(d.sections.iter().any(|s| !s.synonyms.is_empty()));
}

#[test]
fn courir_fr_en() {
    let b = built("courir", true);
    let p = &b.pack;
    let e = p
        .bilingual(&hit(p, "courir", "fr"), &lang("en"))
        .unwrap()
        .unwrap();
    assert_eq!(e.sections[0].pos_label, "verb");
    let g0 = &e.sections[0].senses[0];
    assert_eq!(g0.origin, Origin::Gloss);
    assert!(g0.translations.iter().any(|t| t.word == "to run"));
    // The only real French example of courir sits on "to go".
    let g2 = &e.sections[0].senses[2];
    assert_eq!(g2.translations[0].word, "to go");
    assert!(
        g2.examples
            .iter()
            .any(|x| x.translation.as_deref() == Some("Go get my book!"))
    );
    let g1 = &e.sections[0].senses[1];
    let words: Vec<_> = g1.translations.iter().map(|t| t.word.as_str()).collect();
    assert_eq!(words, ["to hurry", "to rush"]);
    assert_eq!(e.pronunciations[0].ipa, "/ku.ʁiʁ/");
}

#[test]
fn maison_fr_en_and_inflection() {
    let b = built("maison", true);
    let p = &b.pack;
    let e = p
        .bilingual(&hit(p, "maison", "fr"), &lang("en"))
        .unwrap()
        .unwrap();
    assert_eq!(e.sections[0].pos_label, "feminine noun");
    assert!(
        e.sections[0].senses[0]
            .translations
            .iter()
            .any(|t| t.word == "house")
    );
    assert!(e.sections[0].forms.iter().any(|f| f.form == "maisons"));
    let adj = e.sections.iter().find(|s| s.pos == "adj").unwrap();
    assert_eq!(adj.pos_label, "adjective");
    let inhouse = adj
        .senses
        .iter()
        .find(|g| g.translations[0].word == "in-house")
        .unwrap();
    assert_eq!(inhouse.indicator.as_deref(), Some("employment"));

    let h = p.find("maisons", None).unwrap();
    assert_eq!(h[0].word, "maison");
    assert_eq!(h[0].match_kind, MatchKind::Inflection);
    let h = p.find("ran", None).unwrap();
    assert_eq!(h[0].word, "run");
    assert_eq!(h[0].match_kind, MatchKind::Inflection);
}

#[test]
fn form_of_stubs_and_counts() {
    let b = built("stubs", true);
    // "runned" (synthetic) and "rin" past participle (real) are stubs.
    assert_eq!(b.stats.inputs[1].form_of, 2);
    assert_eq!(b.stats.stub_forms_resolved, 1);
    let p = &b.pack;
    let h = p.find("runned", None).unwrap();
    assert_eq!(
        (h[0].word.as_str(), h[0].match_kind),
        ("run", MatchKind::Inflection)
    );
    // No headword is created for a stub.
    assert!(
        p.find("runned", Some(&lang("en")))
            .unwrap()
            .iter()
            .all(|h| h.word == "run")
    );
    let origins: std::collections::HashMap<_, _> = b.stats.origins.iter().cloned().collect();
    assert!(origins["gloss"] > 0 && origins["table"] > 0 && origins["reverse_gloss"] == 1);
}

#[test]
fn no_collocates_flag() {
    let b = built("nocol", false);
    let p = &b.pack;
    let e = p
        .bilingual(&hit(p, "run", "en"), &lang("fr"))
        .unwrap()
        .unwrap();
    assert!(
        e.sections
            .iter()
            .flat_map(|s| &s.senses)
            .all(|g| g.collocates.is_empty())
    );
}

fn with_tatoeba(tag: &str) -> Built {
    built_with(tag, true, Some(fixtures().join("tatoeba")))
}

fn tatoeba(
    groups: &[qamus_core::BilingualSense],
) -> impl Iterator<Item = &qamus_core::ExamplePair> {
    groups
        .iter()
        .flat_map(|g| &g.examples)
        .filter(|x| x.source == qamus_core::ExampleSource::Tatoeba)
}

#[test]
fn tatoeba_meta_and_stats() {
    let b = with_tatoeba("tmeta");
    let m = b.pack.meta();
    assert_eq!(m["tatoeba_export"], "2026-12-05");
    assert!(m["license"].contains("CC BY 2.0 FR"));
    assert!(m["attribution"].contains("Tatoeba") && m["attribution"].contains("author"));
    let t = b.stats.tatoeba.as_ref().unwrap();
    assert_eq!(t.pairs_read, 50);
    assert_eq!(t.pairs_too_long, 2);
    assert_eq!(t.pairs_unresolved, 0);
    assert!(t.pairs_translation > 0 && t.pairs_headword_only > 0);
    let rows: i64 = rusqlite::Connection::open(&b.path)
        .unwrap()
        .query_row(
            "SELECT COUNT(*) FROM examples WHERE source='tatoeba'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(rows as u64, t.inserted_translation + t.inserted_headword);
    // Without --tatoeba-dir nothing changes.
    let plain = built("tplain", true);
    assert!(plain.stats.tatoeba.is_none());
    assert!(!plain.pack.meta().contains_key("tatoeba_export"));
    assert_eq!(plain.pack.meta()["license"], "CC BY-SA 4.0");
}

#[test]
fn tatoeba_run_en_fr_translation_matched() {
    let b = with_tatoeba("trun");
    let p = &b.pack;
    let e = p
        .bilingual(&hit(p, "run", "en"), &lang("fr"))
        .unwrap()
        .unwrap();
    let senses: Vec<_> = e.sections.iter().flat_map(|s| s.senses.clone()).collect();
    let courir = senses
        .iter()
        .find(|g| g.translations.iter().any(|t| t.word == "courir"))
        .unwrap();
    let tat: Vec<_> = courir
        .examples
        .iter()
        .filter(|x| x.source == qamus_core::ExampleSource::Tatoeba)
        .collect();
    // Cap: 2 per translation row; both sentences contain "ran"/"running".
    assert_eq!(tat.len(), 2, "{tat:?}");
    for x in &tat {
        assert_eq!(x.matched, qamus_core::Matched::Translation);
        // EN→FR: English text, French translation, both authors and ids.
        assert!(x.translation.as_deref().is_some_and(|t| !t.is_empty()));
        assert!(x.author.is_some() && x.translation_author.is_some());
        assert!(x.tatoeba_id.is_some() && x.tatoeba_translation_id.is_some());
    }
    // Preference: 20-90 characters before shorter ones ("I run every day.").
    assert!(tat.iter().all(|x| x.text.len() >= 20 && x.text.len() <= 90));
    assert!(tat.iter().any(|x| x.text == "I ran all the way home."));
    // passer arrives through a reverse gloss and gets its own Tatoeba pairs.
    let passer = senses
        .iter()
        .find(|g| g.translations.iter().any(|t| t.word == "passer"))
        .unwrap();
    assert!(
        passer
            .examples
            .iter()
            .any(|x| x.source == qamus_core::ExampleSource::Tatoeba)
    );
    // An author recorded as \N is NULL, not the literal string.
    assert!(
        tatoeba(&senses)
            .chain(e.more_examples.iter())
            .all(|x| x.author.as_deref() != Some("\\N"))
    );
}

#[test]
fn tatoeba_headword_only_pairs_and_caps() {
    let b = with_tatoeba("thead");
    let p = &b.pack;
    let e = p
        .bilingual(&hit(p, "run", "en"), &lang("fr"))
        .unwrap()
        .unwrap();
    // Capped at 5 per headword; there are more than 5 candidates in the data.
    assert_eq!(e.more_examples.len(), 5, "{:#?}", e.more_examples);
    for x in &e.more_examples {
        assert_eq!(x.matched, qamus_core::Matched::Headword);
        assert_eq!(x.source, qamus_core::ExampleSource::Tatoeba);
        assert!(x.translation.is_some());
        assert!(x.translation_author.is_some() && x.tatoeba_translation_id.is_some());
        assert!(x.tatoeba_id.is_some());
    }
    // At least one has a real author on both sides.
    assert!(
        e.more_examples
            .iter()
            .any(|x| x.author.is_some() && x.translation_author.is_some())
    );
    // Pairs over 200 characters are skipped.
    let conn = rusqlite::Connection::open(&b.path).unwrap();
    let long: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM examples WHERE source = 'tatoeba' AND (length(text) > 200 OR length(translation) > 200)",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(long, 0);
    // Caps on every key: 2 per translation row, 5 per headword-only key.
    let over: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM (SELECT COUNT(*) n FROM examples WHERE source='tatoeba' \
             AND matched='translation' GROUP BY translation_id, text_lang HAVING n > 2)",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(over, 0);
    let over: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM (SELECT COUNT(*) n FROM examples WHERE source='tatoeba' \
             AND matched='headword' GROUP BY section_id, text_lang HAVING n > 5)",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(over, 0);
}

#[test]
fn tatoeba_courir_fr_en() {
    let b = with_tatoeba("tcourir");
    let p = &b.pack;
    let e = p
        .bilingual(&hit(p, "courir", "fr"), &lang("en"))
        .unwrap()
        .unwrap();
    let g0 = &e.sections[0].senses[0];
    assert!(g0.translations.iter().any(|t| t.word == "to run"));
    let tat: Vec<_> = tatoeba(&e.sections[0].senses).collect();
    assert!(!tat.is_empty());
    // FR→EN: French text, English translation.
    let on_run: Vec<_> = tatoeba(std::slice::from_ref(g0)).collect();
    assert_eq!(on_run.len(), 2);
    assert!(on_run.iter().any(|x| x.text == "Je cours tous les jours."));
    assert!(
        on_run
            .iter()
            .any(|x| x.translation.as_deref() == Some("I run every day."))
    );
    assert!(on_run.iter().all(|x| x.author.is_some()));
    assert!(on_run.iter().all(|x| x.translation_author.is_some()));
    // Headword-only French pairs sit in "more examples".
    assert!(
        e.more_examples
            .iter()
            .all(|x| x.matched == qamus_core::Matched::Headword)
    );
}

#[test]
fn no_empty_json_arrays_are_stored() {
    let b = with_tatoeba("tnull");
    let conn = rusqlite::Connection::open(&b.path).unwrap();
    for (table, col) in [
        ("translations", "labels"),
        ("translations", "collocates"),
        ("senses", "labels"),
        ("senses", "domains"),
        ("pos_sections", "forms"),
        ("pos_sections", "ipa"),
    ] {
        let n: i64 = conn
            .query_row(
                &format!("SELECT COUNT(*) FROM {table} WHERE {col} = '[]'"),
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(n, 0, "{table}.{col}");
    }
}

#[test]
fn section_forms_have_no_duplicate_spellings() {
    let b = built("forms", true);
    let p = &b.pack;
    let e = p
        .bilingual(&hit(p, "run", "en"), &lang("fr"))
        .unwrap()
        .unwrap();
    for s in &e.sections {
        let mut seen = std::collections::HashSet::new();
        assert!(
            s.forms.iter().all(|f| seen.insert(f.form.clone())),
            "{:?}",
            s.forms
        );
    }
}

fn count(path: &Path, sql: &str) -> i64 {
    rusqlite::Connection::open(path)
        .unwrap()
        .query_row(sql, [], |r| r.get(0))
        .unwrap()
}

#[test]
fn slim_drops_untranslated_headwords_and_full_keeps_them() {
    // "plinth" (synthetic, last line of en.jsonl) has no translation.
    let q = "SELECT COUNT(*) FROM headwords WHERE word = 'plinth'";
    let forms = "SELECT COUNT(*) FROM form_index WHERE form_norm = 'plinths'";
    let senses = "SELECT COUNT(*) FROM senses s JOIN pos_sections p ON p.id = s.section_id \
                  JOIN headwords h ON h.id = p.headword_id WHERE h.word = 'plinth'";

    let full = built_full("full", true, None, true);
    assert_eq!(count(&full.path, q), 1);
    assert_eq!(count(&full.path, forms), 1);
    assert!(count(&full.path, senses) > 0);
    assert_eq!(full.pack.meta()["coverage"], "full");
    assert!(full.stats.slimmed.is_none());

    let slim = built_full("slim", true, None, false);
    assert_eq!(count(&slim.path, q), 0);
    assert_eq!(count(&slim.path, forms), 0);
    assert_eq!(count(&slim.path, senses), 0);
    assert_eq!(slim.pack.meta()["coverage"], "translated");
    let s = slim.stats.slimmed.unwrap();
    assert_eq!(s.headwords, 1);
    assert!(s.senses >= 1);
    // Translated words and every French headword survive.
    assert!(
        slim.pack
            .find("run", Some(&lang("en")))
            .is_ok_and(|h| !h.is_empty())
    );
    for w in ["courir", "maison", "course", "passer"] {
        assert_eq!(
            count(
                &slim.path,
                &format!("SELECT COUNT(*) FROM headwords WHERE lang='fr' AND word='{w}'")
            ),
            1,
            "{w}"
        );
    }
    // No dangling references (Db::slim already checks; recheck from outside).
    assert_eq!(
        count(
            &slim.path,
            "SELECT COUNT(*) FROM translations WHERE origin_sense_id IS NOT NULL \
             AND origin_sense_id NOT IN (SELECT id FROM senses)"
        ),
        0
    );
}

#[test]
fn audio_is_imported_capped_and_exposed_by_the_reader() {
    let b = built("audio", true);
    // English: one file per mapped accent, BrE first (tag), AmE by file-name prefix.
    let e = b
        .pack
        .definition(&hit(&b.pack, "dictionary", "en"))
        .unwrap();
    let files: Vec<_> = e.audio.iter().map(|a| a.file.as_str()).collect();
    assert_eq!(files, ["En-uk-dictionary.ogg", "En-us-dictionary.ogg"]);
    assert_eq!(e.audio[0].accents, ["BrE"]);
    assert_eq!(e.audio[1].accents, ["AmE"], "California tag, En-us- prefix");
    assert_eq!(
        e.audio[0].ogg_url,
        "https://upload.wikimedia.org/wikipedia/commons/1/1f/En-uk-dictionary.ogg"
    );
    // The entry JSON and bilingual entry carry it too.
    let bi = b
        .pack
        .bilingual(&hit(&b.pack, "dictionary", "en"), &lang("fr"))
        .unwrap()
        .unwrap();
    assert_eq!(bi.audio.len(), 2);
    // French: four France-tagged files, capped at three, in order.
    let g = b.pack.definition(&hit(&b.pack, "gratis", "fr")).unwrap();
    assert_eq!(g.audio.len(), 3);
    assert_eq!(g.audio[0].file, "LL-Q150 (fra)-Lyokoï-gratis.wav");
    assert_eq!(g.audio[0].accents, ["France", "Lyon"]);
    assert_eq!(count(&b.path, "SELECT COUNT(*) FROM audio"), 6);
    assert!(b.stats.tables.iter().any(|(t, n)| t == "audio" && *n == 6));
    // Headwords without recordings have none.
    assert!(
        b.pack
            .definition(&hit(&b.pack, "run", "en"))
            .unwrap()
            .audio
            .is_empty()
    );
}

#[test]
fn slim_removes_audio_rows_of_dropped_headwords() {
    let full = built_full("audio-full", true, None, true);
    let q = "SELECT COUNT(*) FROM audio a JOIN headwords h ON h.id = a.headword_id WHERE h.word = 'plinth'";
    assert_eq!(count(&full.path, q), 1);
    let slim = built_full("audio-slim", true, None, false);
    assert_eq!(count(&slim.path, q), 0);
    assert_eq!(
        count(&slim.path, "SELECT COUNT(*) FROM audio"),
        5,
        "kept headwords keep their recordings (dictionary 2, gratis 3)"
    );
    assert_eq!(
        count(
            &slim.path,
            "SELECT COUNT(*) FROM audio WHERE headword_id NOT IN (SELECT id FROM headwords)"
        ),
        0
    );
}

#[test]
fn built_pack_keeps_the_v1_schema_markers() {
    // Old clients check user_version and pack_meta.schema only.
    let b = built("audio-compat", true);
    assert_eq!(count(&b.path, "PRAGMA user_version"), 1);
    assert_eq!(b.pack.meta()["schema"], "1");
}
