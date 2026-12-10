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

#[test]
fn suggest_is_a_subcommand_and_offline_a_lookup_flag() {
    let subs = subcommand_names();
    assert!(subs.contains(&"suggest".to_string()));
    let norm = |a: &[&str]| -> Vec<String> {
        normalize_args(a.iter().map(OsString::from).collect(), &subs, &[])
            .into_iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect()
    };
    assert_eq!(norm(&["suggest", "hou"]), ["suggest", "hou"]);
    assert_eq!(
        norm(&["--no-pager", "suggest", "hou", "--json"]),
        ["--no-pager", "suggest", "hou", "--json"]
    );
    assert_eq!(norm(&["--offline", "run"]), ["lookup", "--offline", "run"]);

    let cli = Cli::try_parse_from(["qamus", "suggest", "hou", "--limit", "5", "-l", "fr"]).unwrap();
    let Some(Command::Suggest(a)) = cli.command else {
        panic!("suggest expected");
    };
    assert_eq!((a.prefix, a.limit), (vec!["hou".to_string()], 5));
    assert_eq!(a.lang.unwrap().as_str(), "fr");
    let cli = Cli::try_parse_from(["qamus", "lookup", "run", "--offline"]).unwrap();
    let Some(Command::Lookup(a)) = cli.command else {
        panic!("lookup expected");
    };
    assert!(a.offline);
}

#[test]
fn offline_flag_or_env() {
    assert!(resolve_offline(true, None));
    assert!(resolve_offline(false, Some("1")));
    assert!(resolve_offline(false, Some("TRUE")));
    assert!(!resolve_offline(false, Some("0")));
    assert!(!resolve_offline(false, None));
}

#[test]
fn suggestions_serialize_as_documented() {
    let v = serde_json::to_value(vec![Suggestion {
        word: "house".into(),
        lang: code("en"),
        matched: SuggestMatch::Prefix,
    }])
    .unwrap();
    assert_eq!(
        v,
        serde_json::json!([{"word": "house", "lang": "en", "matched": "prefix"}])
    );
}

fn fuzzy(word: &str, l: &str) -> Suggestion {
    Suggestion {
        word: word.into(),
        lang: code(l),
        matched: SuggestMatch::Fuzzy,
    }
}

#[test]
fn not_found_json_lists_close_spellings_only_when_there_are_some() {
    let v: serde_json::Value = serde_json::from_str(&not_found_json("hous", &[])).unwrap();
    assert_eq!(
        v,
        serde_json::json!({"schema": 2, "found": false, "query": "hous"})
    );
    let v: serde_json::Value = serde_json::from_str(&not_found_json(
        "hous",
        &[fuzzy("house", "en"), fuzzy("hour", "en")],
    ))
    .unwrap();
    assert_eq!(
        v["did_you_mean"],
        serde_json::json!([{"word": "house", "lang": "en"}, {"word": "hour", "lang": "en"}])
    );
    assert_eq!(v["found"], false);
}

#[test]
fn did_you_mean_text_lists_each_word_once() {
    let r = Renderer::new(vec![]);
    assert_eq!(r.did_you_mean(&[]), None);
    let t = r
        .did_you_mean(&[
            fuzzy("main", "en"),
            fuzzy("main", "fr"),
            fuzzy("maison", "fr"),
        ])
        .unwrap();
    assert_eq!(plain(t), "Did you mean: main, maison?");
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
        audio: vec![],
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
                audio: vec![],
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
        audio: vec![],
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

// ---- framed layout (width 60, colour off) ------------------------------------------

fn framed(width: usize) -> Renderer {
    Renderer::new(vec![]).with_frame(width)
}

/// Every line of a frame is at most `width` columns wide.
fn assert_fits(text: &str, width: usize) {
    for l in text.lines() {
        assert!(wrap::width(l) <= width, "{} cols: {l:?}", wrap::width(l));
    }
}

fn rule(joint: char) -> String {
    format!("{}{joint}{}", "─".repeat(7), "─".repeat(52))
}

#[test]
fn frame_rules_gutter_and_header_for_a_bilingual_entry() {
    let text = plain(framed(60).bilingual(&run_entry()));
    assert_fits(&text, 60);
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines[0], rule('┬'));
    assert_eq!(
        lines[1],
        format!(
            "       │ run  BrE rʌn, AmE rən{}English → French",
            " ".repeat(14)
        )
    );
    assert_eq!(lines[2], rule('┼'));
    assert_eq!(lines[3], "   A   │ noun");
    assert_eq!(lines[4], "       │");
    assert_eq!(lines[5], "   1   │ (act or period of running)  course f");
    assert_eq!(lines[6], "       │   ▸ a two-mile run");
    assert_eq!(lines[7], "       │     une course de deux miles");
    assert!(text.contains("   2   │ (flight)  en fuite, en cavale  informal\n"));
    // section break, forms on the POS line, then numbering restarts
    assert!(text.contains(&format!(
        "{}\n   B   │ transitive verb  prét ran · pp run\n",
        rule('┼')
    )));
    // 52 columns of text in a 51-column content area: the domain wraps
    assert!(
        text.contains("   1   │ (cover by running)  courir  [race, distance]\n       │ Sports\n")
    );
    assert!(text.contains(&format!(
        "{}\n       │ More examples\n       │   ▸ I run daily.",
        rule('┼')
    )));
    // closing rule, then the footer below it (wrapped to the width)
    let n = lines.len();
    assert_eq!(lines[n - 3], rule('┴'));
    assert_eq!(
        lines[n - 2],
        "  Wiktionary via Kaikki (CC BY-SA 4.0) · Tatoeba (CC BY 2.0"
    );
    assert_eq!(lines[n - 1], "  FR) · qamus --about");
}

#[test]
fn long_indicator_and_translations_wrap_with_a_hanging_indent() {
    let mut e = entry("serendipity", "en", "fr");
    e.sections.push(BilingualSection {
        pos: "noun".into(),
        pos_label: "noun".into(),
        forms: vec![],
        senses: vec![sense(
            Some("fortunate discovery made by accident or chance"),
            vec![
                item("heureux hasard", Some("m")),
                item("sérendipité", Some("f")),
                item("découverte fortuite", Some("f")),
            ],
            Origin::Table,
        )],
    });
    let text = plain(framed(60).bilingual(&e));
    assert_fits(&text, 60);
    assert!(
        text.contains(
            "   1   │ (fortunate discovery made by accident or chance)\n\
             \x20      │ heureux hasard m, sérendipité f, découverte\n\
             \x20      │ fortuite f\n"
        ),
        "{text}"
    );
}

#[test]
fn example_lines_wrap_under_the_text_and_the_tatoeba_tag_aligns_right() {
    let mut e = entry("run", "en", "fr");
    let mut s = sense(None, vec![item("courir", None)], Origin::Table);
    s.examples = vec![
        // short: the tag fits on the first line, flush right
        ex("Tom runs.", "Tom court.", ExampleSource::Tatoeba),
        // long: no room on the first line, the tag goes on the last; lines hang under the text
        ex(
            "Every morning before breakfast she runs along the river with her dog",
            "Chaque matin avant le petit-déjeuner elle court le long de la rivière avec son chien",
            ExampleSource::Tatoeba,
        ),
        // both lines full: the tag gets a line of its own, still flush right
        ex(
            &format!("{} {}", "x".repeat(47), "y".repeat(45)),
            "z",
            ExampleSource::Tatoeba,
        ),
    ];
    e.sections.push(BilingualSection {
        pos: "verb".into(),
        pos_label: "verb".into(),
        forms: vec![],
        senses: vec![s],
    });
    let text = plain(framed(60).bilingual(&e));
    assert_fits(&text, 60);
    // content width is 51: "  ▸ Tom runs." (13) + padding + "Tatoeba" (7)
    assert!(
        text.contains(&format!(
            "       │   ▸ Tom runs.{}Tatoeba\n",
            " ".repeat(31)
        )),
        "{text}"
    );
    assert!(text.contains("       │     Tom court.\n"), "{text}");
    // the first line is full, so the tag goes flush right on the last text line
    let wrapped = format!(
        "       │   ▸ Every morning before breakfast she runs along\n\
         \x20      │     the river with her dog{}Tatoeba\n\
         \x20      │     Chaque matin avant le petit-déjeuner elle court\n\
         \x20      │     le long de la rivière avec son chien\n",
        " ".repeat(18)
    );
    assert!(text.contains(&wrapped), "{text}");
    assert!(
        text.contains(&format!(
            "       │   ▸ {}\n       │     {}\n       │ {}Tatoeba\n",
            "x".repeat(47),
            "y".repeat(45),
            " ".repeat(44)
        )),
        "{text}"
    );
}

#[test]
fn from_french_entry_tag_aligns_right_when_it_fits() {
    let text = plain(framed(60).bilingual(&run_entry()));
    let tagged = text
        .lines()
        .find(|l| l.contains("foulée"))
        .expect("reverse gloss line");
    assert!(tagged.starts_with("   3   │ foulée f"), "{tagged}");
    assert!(tagged.ends_with("from French entry"), "{tagged}");
    assert_eq!(wrap::width(tagged), 60);
    // too narrow: it goes flush right on a line of its own
    let mut e = entry("run", "en", "fr");
    e.sections.push(BilingualSection {
        pos: "noun".into(),
        pos_label: "noun".into(),
        forms: vec![],
        senses: vec![sense(
            None,
            vec![item("une très longue traduction", None)],
            Origin::ReverseGloss,
        )],
    });
    let text = plain(framed(40).bilingual(&e));
    assert_fits(&text, 40);
    assert!(!text.contains("(from French entry)"), "{text}");
    assert!(
        text.contains(&format!("       │ {}from French entry\n", " ".repeat(14))),
        "{text}"
    );
}

#[test]
fn inflection_note_and_header_alignment() {
    let mut e = run_entry();
    e.query = "ran".into();
    e.match_kind = MatchKind::Inflection;
    e.pronunciations = vec![Pronunciation {
        ipa: "/ɹʌn/".into(),
        accents: vec!["BrE".into(), "AmE".into()],
    }];
    let text = plain(framed(60).bilingual(&e));
    let lines: Vec<&str> = text.lines().collect();
    assert!(lines[1].starts_with("       │ run  ɹʌn "), "{}", lines[1]);
    assert!(lines[1].ends_with("English → French"));
    assert_eq!(wrap::width(lines[1]), 60);
    assert_eq!(lines[2], "       │ “ran” is an inflected form of run");
}

#[test]
fn direction_moves_to_the_next_line_when_the_header_is_too_long() {
    let mut e = entry("antidisestablishmentarianism", "en", "fr");
    e.pronunciations = vec![Pronunciation {
        ipa: "/ˌæn.ti.dɪs.ɪˌstæb.lɪʃ.mənˈtɛə.ɹi.ə.nɪ.zəm/".into(),
        accents: vec!["BrE".into(), "AmE".into()],
    }];
    e.sections.push(BilingualSection {
        pos: "noun".into(),
        pos_label: "noun".into(),
        forms: vec![],
        senses: vec![sense(None, vec![item("x", None)], Origin::Table)],
    });
    let text = plain(framed(60).bilingual(&e));
    assert_fits(&text, 60);
    assert!(text.contains("\n       │ English → French\n"), "{text}");
}

#[test]
fn frame_overview() {
    let ov = Overview {
        schema: 2,
        query: "run".into(),
        cards: vec![
            Card::Definition {
                lang: code("en"),
                headword: "run".into(),
                audio: vec![],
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
    let text = plain(framed(60).overview(&ov));
    assert_fits(&text, 60);
    let expected = [
        rule('┬'),
        format!("       │ run{}English", " ".repeat(41)),
        rule('┼'),
        "  def  │ noun  An act of running.".to_string(),
        rule('┼'),
        "  syn  │ sprint, dash".to_string(),
        rule('┼'),
        "  →fr  │ noun  (act)  foulée f".to_string(),
        rule('┼'),
        "       │ No offline data installed".to_string(),
        "       │ More: --fr  --def".to_string(),
        rule('┴'),
    ]
    .join("\n")
        + "\n";
    assert_eq!(text, expected);
}

#[test]
fn frame_definition_with_subsenses_and_synonyms() {
    let leaf = |g: &str| DefinitionSense {
        gloss: g.into(),
        labels: vec![],
        domains: vec![],
        qualifier: None,
        examples: vec![],
        subsenses: vec![],
    };
    let mut first = leaf("To move swiftly on foot.");
    first.subsenses = vec![leaf("To go at a fast pace."), leaf("To flee.")];
    first.examples = vec![ex("I run.", "Je cours.", ExampleSource::Wiktionary)];
    let d = DefinitionEntry {
        schema: 2,
        query: "run".into(),
        headword: "run".into(),
        lang: code("en"),
        match_kind: MatchKind::Exact,
        audio: vec![],
        pronunciations: vec![],
        sections: vec![DefinitionSection {
            pos: "verb".into(),
            pos_label: "verb".into(),
            forms: vec![],
            senses: vec![first, leaf("To manage.")],
            synonyms: vec!["sprint".into(), "dash".into()],
        }],
        pack: None,
        source: "wiktionary".into(),
        provenance: Some(Provenance {
            source: "wiktionary".into(),
            cached: false,
            stale: false,
            fetched_at: qamus_core::cache::now_unix(),
        }),
    };
    let text = plain(framed(60).definition(&d));
    assert_fits(&text, 60);
    let lines: Vec<&str> = text.lines().collect();
    assert!(lines[1].ends_with("Definition · English"), "{}", lines[1]);
    assert_eq!(lines[3], "   A   │ verb");
    assert_eq!(lines[5], "   1   │ To move swiftly on foot.");
    assert_eq!(lines[6], "       │   ▸ I run.");
    assert_eq!(lines[7], "       │     Je cours.");
    assert_eq!(lines[8], "       │   a  To go at a fast pace.");
    assert_eq!(lines[9], "       │   b  To flee.");
    assert_eq!(lines[10], "   2   │ To manage.");
    assert_eq!(lines[11], "       │ Synonyms: sprint, dash");
    // REST provenance goes below the closing rule
    let close = lines
        .iter()
        .position(|l| l.starts_with("───────┴"))
        .unwrap();
    assert!(lines[close + 1].starts_with("  Source: en.wiktionary.org"));
}

#[test]
fn style_flag_and_env_resolution() {
    assert_eq!(
        resolve_style(Some(StyleArg::Full), Some("plain")),
        StyleWhen::Full
    );
    assert_eq!(resolve_style(None, Some("plain")), StyleWhen::Plain);
    assert_eq!(resolve_style(None, Some("bogus")), StyleWhen::Auto);
    assert_eq!(resolve_style(None, None), StyleWhen::Auto);
    assert_eq!(
        run(&["--style", "full", "maison"]),
        ["--style", "full", "lookup", "maison"]
    );
    assert_eq!(
        run(&["--style=plain", "maison"]),
        ["--style=plain", "lookup", "maison"]
    );
}

#[test]
fn read_query_takes_the_first_line_trimmed() {
    let q = |b: &[u8]| read_query(b).map_err(|e| e.to_string());
    assert_eq!(q(b"maison\n").unwrap(), "maison");
    assert_eq!(q(b"  house  ").unwrap(), "house");
    assert_eq!(q(b"first\r\nsecond\n").unwrap(), "first");
    assert_eq!(q(b"first\rsecond").unwrap(), "first");
    assert_eq!(q(b"\nsecond").unwrap(), "");
    assert_eq!(q(b"").unwrap(), "");
    assert_eq!(q("\u{e9}l\u{e8}ve".as_bytes()).unwrap(), "\u{e9}l\u{e8}ve");
}

#[test]
fn read_query_rejects_long_and_non_utf8_input() {
    let ok = vec![b'a'; STDIN_MAX];
    assert_eq!(read_query(&ok[..]).unwrap().len(), STDIN_MAX);
    let long = vec![b'a'; STDIN_MAX + 1];
    let err = read_query(&long[..]).unwrap_err().to_string();
    assert!(err.contains("input too long"), "{err}");
    assert!(read_query(&b"caf\xe9"[..]).is_err());
    // Too long wins even when the rest is not text.
    let mut junk = vec![0xff; STDIN_MAX + 1];
    junk[0] = b'a';
    assert!(
        read_query(&junk[..])
            .unwrap_err()
            .to_string()
            .contains("too long")
    );
}

#[test]
fn stdin_flag_parses_for_lookup_suggest_and_the_shorthand() {
    let subs = subcommand_names();
    let norm = |a: &[&str]| -> Vec<String> {
        let a = normalize_args(
            a.iter().map(OsString::from).collect(),
            &subs,
            &["fr".into()],
        );
        std::iter::once("qamus".to_string())
            .chain(a.into_iter().map(|a| a.to_string_lossy().into_owned()))
            .collect()
    };
    let args = norm(&["--stdin", "--fr", "--offline"]);
    assert_eq!(args[1], "lookup");
    let cli = Cli::try_parse_from(args).unwrap();
    let Some(Command::Lookup(a)) = cli.command else {
        panic!("lookup expected");
    };
    assert!(a.stdin && a.words.is_empty() && a.offline);
    assert_eq!(a.to.unwrap().as_str(), "fr");

    let cli = Cli::try_parse_from(norm(&["lookup", "--stdin", "--def", "--json"])).unwrap();
    assert!(matches!(cli.command, Some(Command::Lookup(a)) if a.stdin && a.def));

    let cli = Cli::try_parse_from([
        "qamus", "suggest", "--stdin", "--limit", "3", "-l", "fr", "--json",
    ])
    .unwrap();
    let Some(Command::Suggest(a)) = cli.command else {
        panic!("suggest expected");
    };
    assert!(a.stdin && a.prefix.is_empty() && a.limit == 3 && a.json);
}

#[test]
fn stdin_conflicts_with_a_positional_and_lookup_needs_one_source() {
    assert!(Cli::try_parse_from(["qamus", "lookup", "run", "--stdin"]).is_err());
    assert!(Cli::try_parse_from(["qamus", "suggest", "hou", "--stdin"]).is_err());
    assert!(Cli::try_parse_from(["qamus", "lookup"]).is_err());
}

#[test]
fn bare_qamus_opens_the_tui_only_on_a_full_terminal() {
    assert_eq!(bare_action(true, true, true), BareAction::Tui);
    // Piped output or input keeps today's behaviour: the help text.
    assert_eq!(bare_action(true, false, true), BareAction::Help);
    assert_eq!(bare_action(false, true, true), BareAction::Help);
    assert_eq!(bare_action(false, false, true), BareAction::Help);
    // A build without the `tui` feature never opens it.
    assert_eq!(bare_action(true, true, false), BareAction::Help);
}

// ---- pronunciation audio ---------------------------------------------------

fn rec() -> Audio {
    Audio::new(
        "En-uk-run.ogg".into(),
        "a/En-uk-run.ogg",
        "t/En-uk-run.ogg.mp3",
        vec!["BrE".into()],
    )
    .unwrap()
}

#[test]
fn say_parses_with_accent_and_conflicts_with_json_def_and_to() {
    let parse = |a: &[&str]| {
        let mut v = vec!["qamus".to_owned()];
        v.extend(run(a));
        Cli::try_parse_from(v)
    };
    let cli = parse(&["run", "--say", "--accent", "AmE", "-l", "en"]).unwrap();
    let Some(Command::Lookup(a)) = cli.command else {
        panic!("lookup expected");
    };
    assert!(a.say);
    assert_eq!(a.accent.as_deref(), Some("AmE"));
    // Usage errors (clap exits 2).
    assert!(parse(&["run", "--say", "--json"]).is_err());
    assert!(parse(&["run", "--say", "--def"]).is_err());
    assert!(parse(&["run", "--say", "--fr"]).is_err());
    assert!(parse(&["run", "--accent", "AmE"]).is_err(), "needs --say");
}

#[test]
fn headers_show_a_dim_note_only_when_there_is_audio() {
    let mut e = run_entry();
    let without = plain(Renderer::new(vec![]).bilingual(&e));
    assert!(!without.contains('♪'));
    e.audio = vec![rec()];
    let with = plain(Renderer::new(vec![]).bilingual(&e));
    assert!(with.lines().next().unwrap().ends_with("♪"), "{with}");
    // Everything else is unchanged.
    assert_eq!(with.replacen("  ♪", "", 1), without);
    // Framed layout too.
    let framed = plain(framed(60).bilingual(&e));
    assert!(framed.contains('♪'));
}

#[test]
fn overview_card_note_and_say_hint() {
    let ov = |audio: Vec<Audio>, more: &[&str]| Overview {
        schema: 2,
        query: "run".into(),
        cards: vec![Card::Definition {
            lang: code("en"),
            headword: "run".into(),
            audio,
            pronunciations: vec![],
            senses: vec![],
        }],
        more: more.iter().map(|s| (*s).to_owned()).collect(),
        notice: None,
    };
    let text = plain(Renderer::new(vec![]).overview(&ov(vec![rec()], &["--def", "--say"])));
    assert!(text.contains("run  ♪\n"), "{text}");
    assert!(text.trim_end().ends_with("More: --def  --say"));
    let text = plain(Renderer::new(vec![]).overview(&ov(vec![], &["--def"])));
    assert!(!text.contains('♪') && !text.contains("--say"));
}

#[test]
fn about_mentions_commons_recordings() {
    let text = plain(Renderer::new(vec![]).about(&[], None, None));
    assert!(text.contains("streamed from Wikimedia Commons on"));
    assert!(text.contains("licence is on its Commons page"));
}
