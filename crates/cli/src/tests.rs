use std::ffi::OsString;

use qamus_core::*;

use super::*;

fn run(args: &[&str]) -> Vec<String> {
    run_with(args, &["en", "fr"])
}

fn run_with(args: &[&str], langs: &[&str]) -> Vec<String> {
    let subs: Vec<String> = ["help", "lookup", "cache", "data"].map(String::from).into();
    let langs: Vec<String> = langs.iter().map(|s| s.to_string()).collect();
    normalize_args(args.iter().map(OsString::from).collect(), &subs, &langs)
        .into_iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect()
}

#[test]
fn global_flag_before_subcommand() {
    assert_eq!(
        run(&["--color", "never", "cache", "stats"]),
        ["--color", "never", "cache", "stats"]
    );
    assert_eq!(
        run(&["--no-pager", "data", "list"]),
        ["--no-pager", "data", "list"]
    );
}

#[test]
fn shorthand_inserts_lookup() {
    assert_eq!(run(&["maison"]), ["lookup", "maison"]);
    assert_eq!(run(&["ice", "cream"]), ["lookup", "ice", "cream"]);
    assert_eq!(
        run(&["--color=never", "maison", "-l", "fr"]),
        ["--color=never", "lookup", "maison", "-l", "fr"]
    );
    assert_eq!(
        run(&["--no-pager", "--color", "never", "élève"]),
        ["--no-pager", "--color", "never", "lookup", "élève"]
    );
}

#[test]
fn empty_help_and_about_untouched() {
    assert!(run(&[]).is_empty());
    assert_eq!(run(&["--help"]), ["--help"]);
    assert_eq!(run(&["--color", "never", "-V"]), ["--color", "never", "-V"]);
    assert_eq!(run(&["--about"]), ["--about"]);
    assert_eq!(run(&["--no-pager", "--about"]), ["--no-pager", "--about"]);
}

#[test]
fn language_flags_become_to() {
    assert_eq!(run(&["run", "--fr"]), ["lookup", "run", "--to", "fr"]);
    assert_eq!(run(&["courir", "--en"]), ["lookup", "courir", "--to", "en"]);
    assert_eq!(
        run(&["--color", "never", "--fr", "run", "--no-pager"]),
        [
            "--color",
            "never",
            "lookup",
            "--to",
            "fr",
            "run",
            "--no-pager"
        ]
    );
    assert_eq!(run(&["run", "--to", "fr"]), ["lookup", "run", "--to", "fr"]);
    assert_eq!(
        run(&["run", "--fr", "-l", "en", "--json"]),
        ["lookup", "run", "--to", "fr", "-l", "en", "--json"]
    );
}

#[test]
fn unknown_codes_and_real_flags_are_left_alone() {
    // Not a language of the packs: clap will reject it.
    assert_eq!(run(&["run", "--xx"]), ["lookup", "run", "--xx"]);
    assert_eq!(
        run_with(&["run", "--de"], &["en", "fr"]),
        ["lookup", "run", "--de"]
    );
    assert_eq!(
        run_with(&["run", "--de"], &["de"]),
        ["lookup", "run", "--to", "de"]
    );
    // Real flags are never taken for languages, even if a pack had such a code.
    assert_eq!(
        run_with(&["run", "--def", "--json", "--to", "fr"], &["def", "to"]),
        ["lookup", "run", "--def", "--json", "--to", "fr"]
    );
    // After `--` everything is a word.
    assert_eq!(run(&["--", "--fr"]), ["lookup", "--", "--fr"]);
}

#[test]
fn clap_accepts_the_normalized_forms() {
    let args = run(&["run", "--fr", "-l", "en", "--json", "--no-pager"]);
    let cli = Cli::try_parse_from(std::iter::once("qamus".to_string()).chain(args)).unwrap();
    let Some(Command::Lookup(a)) = cli.command else {
        panic!("lookup expected");
    };
    assert_eq!(a.to.unwrap().as_str(), "fr");
    assert_eq!(a.lang.unwrap().as_str(), "en");
    assert!(a.json && cli.global.no_pager);
    assert!(Cli::try_parse_from(["qamus", "lookup", "run", "--xx"]).is_err());
}

// ---- renderer ----------------------------------------------------------------

fn code(c: &str) -> LangCode {
    c.parse().unwrap()
}

fn item(word: &str, gender: Option<&str>) -> TranslationItem {
    TranslationItem {
        word: word.into(),
        gender: gender.map(Into::into),
        labels: vec![],
        note: None,
    }
}

fn ex(text: &str, tr: &str, source: ExampleSource) -> ExamplePair {
    ExamplePair {
        text: text.into(),
        translation: Some(tr.into()),
        source,
        matched: Matched::Translation,
        author: None,
        tatoeba_id: None,
        translation_author: None,
        tatoeba_translation_id: None,
    }
}

fn sense(indicator: Option<&str>, words: Vec<TranslationItem>, origin: Origin) -> BilingualSense {
    BilingualSense {
        indicator: indicator.map(Into::into),
        labels: vec![],
        domains: vec![],
        collocates: vec![],
        translations: words,
        examples: vec![],
        origin,
    }
}

fn entry(headword: &str, source: &str, target: &str) -> BilingualEntry {
    BilingualEntry {
        schema: 2,
        query: headword.into(),
        headword: headword.into(),
        source_lang: code(source),
        target_lang: code(target),
        match_kind: MatchKind::Exact,
        pronunciations: vec![],
        sections: vec![],
        more_examples: vec![],
        pack: PackInfo {
            name: "en-fr".into(),
            version: "t".into(),
            attribution: "Wiktionary via Kaikki (CC BY-SA 4.0) · Tatoeba (CC BY 2.0 FR)".into(),
        },
    }
}

fn plain(s: String) -> String {
    out::finish(s, false)
}

fn run_entry() -> BilingualEntry {
    let mut e = entry("run", "en", "fr");
    e.pronunciations = vec![
        Pronunciation {
            ipa: "/rʌn/".into(),
            accents: vec!["BrE".into()],
        },
        Pronunciation {
            ipa: "/rən/".into(),
            accents: vec!["AmE".into()],
        },
    ];
    let mut s1 = sense(
        Some("act or period of running"),
        vec![item("course", Some("f"))],
        Origin::Table,
    );
    s1.examples = vec![
        ex(
            "a two-mile run",
            "une course de deux miles",
            ExampleSource::Wiktionary,
        ),
        ex("a long run", "une longue course", ExampleSource::Tatoeba),
    ];
    let mut s2 = sense(
        Some("flight"),
        vec![item("en fuite", None), item("en cavale", None)],
        Origin::Table,
    );
    s2.labels = vec!["informal".into()];
    let mut s3 = sense(
        Some("cover by running"),
        vec![item("courir", None)],
        Origin::Table,
    );
    s3.collocates = vec!["race".into(), "distance".into()];
    s3.domains = vec!["sports".into()];
    let rev = sense(None, vec![item("foulée", Some("f"))], Origin::ReverseGloss);
    e.sections = vec![
        BilingualSection {
            pos: "noun".into(),
            pos_label: "noun".into(),
            forms: vec![],
            senses: vec![s1, s2, rev],
        },
        BilingualSection {
            pos: "transitive_verb".into(),
            pos_label: "transitive verb".into(),
            forms: vec![
                Form {
                    form: "ran".into(),
                    tags: vec!["past".into()],
                },
                Form {
                    form: "run".into(),
                    tags: vec!["past".into(), "participle".into()],
                },
                Form {
                    form: "runs".into(),
                    tags: vec!["present".into()],
                },
            ],
            senses: vec![s3],
        },
    ];
    e.more_examples = vec![ex(
        "I run daily.",
        "Je cours tous les jours.",
        ExampleSource::Tatoeba,
    )];
    e
}

#[test]
fn renders_en_fr_entry() {
    let text = plain(Renderer::new(vec![]).bilingual(&run_entry()));
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines[0], "run  | BrE rʌn, AmE rən |");
    assert_eq!(lines[1], "A  noun");
    assert_eq!(lines[2], "  1  (act or period of running)  course f;");
    assert_eq!(lines[3], "     ▸ a two-mile run");
    assert_eq!(lines[4], "       une course de deux miles");
    assert!(text.contains("     ▸ a long run (Tatoeba)"));
    assert!(text.contains("  2  (flight)  en fuite, en cavale  informal;"));
    assert!(text.contains("  3  foulée f;  (from French entry)"));
    assert!(text.contains("B  transitive verb  prét ran  pp run"));
    assert!(text.contains("  1  (cover by running)  courir  [race, distance]  Sports;"));
    assert!(
        text.contains("More examples\n  ▸ I run daily. (Tatoeba)\n    Je cours tous les jours.")
    );
    assert!(
        text.contains(
            "Wiktionary via Kaikki (CC BY-SA 4.0) · Tatoeba (CC BY 2.0 FR) · qamus --about"
        )
    );
}

#[test]
fn verb_form_labels_follow_the_target_language() {
    let mut e = run_entry();
    e.target_lang = code("fr");
    let fr = plain(Renderer::new(vec![]).bilingual(&e));
    assert!(fr.contains("B  transitive verb  prét ran  pp run"));
    e.target_lang = code("de");
    let de = plain(Renderer::new(vec![]).bilingual(&e));
    assert!(de.contains("past ran  pp run"));
}

#[test]
fn renders_fr_en_with_the_same_layout() {
    let mut e = entry("courir", "fr", "en");
    e.pronunciations = vec![Pronunciation {
        ipa: "/ku.ʁiʁ/".into(),
        accents: vec![],
    }];
    let mut s = sense(None, vec![item("to run", None)], Origin::Gloss);
    s.examples = vec![ex(
        "Il court vite.",
        "He runs fast.",
        ExampleSource::Wiktionary,
    )];
    e.sections = vec![BilingualSection {
        pos: "verb".into(),
        pos_label: "verb".into(),
        forms: vec![],
        senses: vec![s],
    }];
    let text = plain(Renderer::new(vec![]).bilingual(&e));
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines[0], "courir  | ku.ʁiʁ |");
    assert_eq!(lines[1], "A  verb");
    assert_eq!(lines[2], "  1  to run;");
    assert_eq!(lines[3], "     ▸ Il court vite.");
    assert_eq!(lines[4], "       He runs fast.");
}

#[test]
fn ipa_variants() {
    let p = |ipa: &str, a: &[&str]| Pronunciation {
        ipa: ipa.into(),
        accents: a.iter().map(|s| s.to_string()).collect(),
    };
    assert_eq!(render::ipa_text(&[p("/x/", &["BrE", "AmE"])]), "| x |");
    assert_eq!(
        render::ipa_text(&[p("/a/", &["BrE"]), p("/b/", &["AmE"])]),
        "| BrE a, AmE b |"
    );
    assert_eq!(render::ipa_text(&[]), "");
}

#[test]
fn renders_overview_and_notice() {
    let ov = Overview {
        schema: 2,
        query: "run".into(),
        cards: vec![
            Card::Definition {
                lang: code("en"),
                headword: "run".into(),
                pronunciations: vec![],
                senses: vec![CardSense {
                    pos_label: "noun".into(),
                    gloss: "An act of running.".into(),
                    labels: vec![],
                }],
            },
            Card::Synonyms {
                lang: code("en"),
                words: vec!["sprint".into(), "dash".into()],
            },
            Card::Translation {
                source_lang: code("en"),
                target_lang: code("fr"),
                senses: vec![CardTranslation {
                    pos_label: "noun".into(),
                    indicator: Some("act".into()),
                    translations: vec![item("foulée", Some("f"))],
                }],
            },
        ],
        more: vec!["--fr".into(), "--def".into()],
        notice: Some("No offline data installed".into()),
    };
    let text = plain(Renderer::new(vec![]).overview(&ov));
    assert!(text.contains("Definition — English\nrun\n  noun  An act of running."));
    assert!(text.contains("Synonyms: sprint, dash"));
    assert!(text.contains("English → French\n  noun  (act)  foulée f"));
    assert!(text.contains("No offline data installed"));
    assert!(text.trim_end().ends_with("More: --fr  --def"));
}

#[test]
fn senses_are_numbered_by_position() {
    // Group ordinals in the pack can have gaps; the display never does.
    let mut e = entry("run", "en", "fr");
    e.sections.push(BilingualSection {
        pos: "noun".into(),
        pos_label: "noun".into(),
        forms: vec![],
        senses: vec![
            sense(None, vec![item("a", None)], Origin::Table),
            sense(None, vec![item("b", None)], Origin::Table),
            sense(None, vec![item("c", None)], Origin::Table),
        ],
    });
    let text = plain(Renderer::new(vec![]).bilingual(&e));
    assert!(text.contains("  1  a;"), "{text}");
    assert!(text.contains("  2  b;"), "{text}");
    assert!(text.contains("  3  c;"), "{text}");
    assert!(!text.contains("  4  "), "{text}");

    let def = |g: &str| DefinitionSense {
        gloss: g.into(),
        labels: vec![],
        domains: vec![],
        qualifier: None,
        examples: vec![],
        subsenses: vec![],
    };
    let d = DefinitionEntry {
        schema: 2,
        query: "run".into(),
        headword: "run".into(),
        lang: code("en"),
        match_kind: MatchKind::Exact,
        pronunciations: vec![],
        sections: vec![DefinitionSection {
            pos: "noun".into(),
            pos_label: "noun".into(),
            forms: vec![],
            senses: vec![def("one"), def("two"), def("three")],
            synonyms: vec![],
        }],
        pack: Some(e.pack.clone()),
        source: "pack".into(),
        provenance: None,
    };
    let text = plain(Renderer::new(vec![]).definition(&d));
    assert!(text.contains("  1  one") && text.contains("  2  two") && text.contains("  3  three"));
}

#[test]
fn regional_labels_are_capped_with_an_ellipsis() {
    let mut s = sense(None, vec![item("x", None)], Origin::Table);
    s.labels = ["informal", "Pennsylvania", "West Virginia", "Ohio"]
        .map(String::from)
        .to_vec();
    let mut e = entry("run", "en", "fr");
    e.sections.push(BilingualSection {
        pos: "noun".into(),
        pos_label: "noun".into(),
        forms: vec![],
        senses: vec![s],
    });
    let text = plain(Renderer::new(vec![]).bilingual(&e));
    assert!(
        text.contains("x;") || text.contains("  informal  Pennsylvania  West Virginia …;"),
        "{text}"
    );
    assert!(
        text.contains("informal  Pennsylvania  West Virginia …;"),
        "{text}"
    );
    assert!(!text.contains("Ohio"));
}
