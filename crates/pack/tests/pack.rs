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
    // Collocates (experimental): the parenthetical of the attached gloss.
    assert_eq!(griller.collocates, ["without stopping"]);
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
