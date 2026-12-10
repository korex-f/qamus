//! Human-readable terminal output in the Oxford-Hachette layout. Pure
//! formatting: takes core results, returns strings with ANSI styles. The
//! caller decides whether to keep or strip them (see `main.rs`).

use std::collections::BTreeMap;
use std::fmt::Write;
use std::path::Path;

use anstyle::{AnsiColor, Style};
use qamus_core::cache::now_unix;
use qamus_core::{
    BilingualEntry, BilingualSection, BilingualSense, Card, DefinitionEntry, DefinitionSense,
    ExamplePair, ExampleSource, Form, LangCode, LanguageInfo, MatchKind, Origin, Overview,
    Pronunciation, Provenance, Stats, TranslationItem, lang_name,
};

mod frame;

#[cfg(feature = "tui")]
pub(crate) use frame::{Doc, Row};

const BOLD: Style = Style::new().bold();
const DIM: Style = Style::new().dimmed();
const DIM_ITALIC: Style = Style::new().dimmed().italic();
const ITALIC: Style = Style::new().italic();
const LETTER: Style = Style::new()
    .bold()
    .fg_color(Some(anstyle::Color::Ansi(AnsiColor::Blue)));
const HEADER: Style = Style::new()
    .bold()
    .fg_color(Some(anstyle::Color::Ansi(AnsiColor::Cyan)));
const REGISTER: Style = Style::new()
    .italic()
    .fg_color(Some(anstyle::Color::Ansi(AnsiColor::Yellow)));
const DOMAIN: Style = Style::new().fg_color(Some(anstyle::Color::Ansi(AnsiColor::Magenta)));
const ERR: Style = Style::new()
    .bold()
    .fg_color(Some(anstyle::Color::Ansi(AnsiColor::Red)));

/// Examples shown per sense.
const MAX_EXAMPLES: usize = 3;
/// Entries of the closing "More examples" block.
const MAX_MORE_EXAMPLES: usize = 5;
/// Register labels shown per sense.
const MAX_LABELS: usize = 3;
/// Domain labels shown per sense.
const MAX_DOMAINS: usize = 2;
/// Regional/geographic labels (capitalised: "US", "West Virginia") shown per
/// sense; more are cut with "…".
const MAX_REGIONS: usize = 2;

pub struct Renderer {
    langs: Vec<LanguageInfo>,
    /// `Some(width)` draws the bat-style frame; `None` is the plain layout.
    frame: Option<usize>,
}

impl Renderer {
    /// `langs` are the languages of the installed packs (names for headers);
    /// the built-in table is the fallback.
    pub fn new(langs: Vec<LanguageInfo>) -> Self {
        Self { langs, frame: None }
    }

    /// Draw entries in the framed layout, `width` columns wide.
    pub fn with_frame(mut self, width: usize) -> Self {
        self.frame = Some(width);
        self
    }

    pub(crate) fn name(&self, code: &LangCode) -> String {
        self.langs
            .iter()
            .find(|l| l.code == *code)
            .map(|l| l.name.clone())
            .or_else(|| lang_name(code).map(str::to_owned))
            .unwrap_or_else(|| code.as_str().to_owned())
    }

    // ---- row layouts (the TUI draws these itself) --------------------------

    /// The entry as laid-out rows `width` columns wide with a `gutter`-column
    /// label column; the same content and wrapping as the framed CLI output.
    #[cfg(feature = "tui")]
    pub(crate) fn bilingual_doc(&self, e: &BilingualEntry, width: usize, gutter: usize) -> Doc {
        frame::bilingual(self, e, width, gutter)
    }

    #[cfg(feature = "tui")]
    pub(crate) fn definition_doc(&self, e: &DefinitionEntry, width: usize, gutter: usize) -> Doc {
        frame::definition(self, e, width, gutter)
    }

    #[cfg(feature = "tui")]
    pub(crate) fn overview_doc(&self, ov: &Overview, width: usize, gutter: usize) -> Doc {
        frame::overview(self, ov, width, gutter)
    }

    // ---- bilingual entry -------------------------------------------------

    pub fn bilingual(&self, e: &BilingualEntry) -> String {
        if let Some(w) = self.frame {
            return frame::bilingual(self, e, w, frame::GUTTER).to_ansi();
        }
        let mut o = String::new();
        headword_line(&mut o, &e.headword, &e.pronunciations, !e.audio.is_empty());
        match_note(&mut o, e.match_kind, &e.query, &e.headword);
        for (i, sec) in e.sections.iter().enumerate() {
            section_line(
                &mut o,
                i,
                &sec.pos_label,
                &sec.forms,
                e.target_lang.as_str(),
            );
            bilingual_senses(&mut o, sec);
        }
        if !e.more_examples.is_empty() {
            let _ = writeln!(o, "\n{DIM}More examples{DIM:#}");
            for ex in e.more_examples.iter().take(MAX_MORE_EXAMPLES) {
                example(&mut o, ex, 2);
            }
        }
        let _ = writeln!(o, "\n{}", pack_footer(&e.pack.attribution));
        o
    }

    // ---- monolingual definition -------------------------------------------

    pub fn definition(&self, e: &DefinitionEntry) -> String {
        if let Some(w) = self.frame {
            return frame::definition(self, e, w, frame::GUTTER).to_ansi();
        }
        let mut o = String::new();
        headword_line(&mut o, &e.headword, &e.pronunciations, !e.audio.is_empty());
        let _ = writeln!(o, "{DIM}{}{DIM:#}", self.name(&e.lang));
        match_note(&mut o, e.match_kind, &e.query, &e.headword);
        for (i, sec) in e.sections.iter().enumerate() {
            section_line(&mut o, i, &sec.pos_label, &sec.forms, e.lang.as_str());
            let w = sec.senses.len().to_string().len();
            for (n, s) in sec.senses.iter().enumerate() {
                definition_sense(&mut o, s, &(n + 1).to_string(), 2, w);
            }
            if !sec.synonyms.is_empty() {
                let _ = writeln!(o, "  {DIM}Synonyms:{DIM:#} {}", sec.synonyms.join(", "));
            }
        }
        match (&e.pack, &e.provenance) {
            (Some(p), _) => {
                let _ = writeln!(o, "\n{}", pack_footer(&p.attribution));
            }
            (None, Some(p)) => {
                let _ = writeln!(o, "\n{}", rest_footer(p));
            }
            _ => {}
        }
        o
    }

    // ---- overview ----------------------------------------------------------

    pub fn overview(&self, ov: &Overview) -> String {
        if let Some(w) = self.frame {
            return frame::overview(self, ov, w, frame::GUTTER).to_ansi();
        }
        let mut o = String::new();
        for (i, card) in ov.cards.iter().enumerate() {
            match card {
                Card::Definition {
                    lang,
                    headword,
                    pronunciations,
                    audio,
                    senses,
                } => {
                    if i > 0 {
                        o.push('\n');
                    }
                    let _ = writeln!(o, "{HEADER}Definition — {}{HEADER:#}", self.name(lang));
                    headword_line(&mut o, headword, pronunciations, !audio.is_empty());
                    let w = senses.iter().map(|s| s.pos_label.chars().count()).max();
                    for s in senses {
                        let pos = pad(&s.pos_label, w.unwrap_or(0));
                        let _ = writeln!(
                            o,
                            "  {DIM_ITALIC}{pos}{DIM_ITALIC:#}  {}{}",
                            s.gloss,
                            labels_text(&s.labels, &[])
                        );
                    }
                }
                Card::Synonyms { words, .. } => {
                    let _ = writeln!(o, "{DIM}Synonyms:{DIM:#} {}", words.join(", "));
                }
                Card::Translation {
                    source_lang,
                    target_lang,
                    senses,
                } => {
                    let _ = writeln!(
                        o,
                        "{HEADER}{} → {}{HEADER:#}",
                        self.name(source_lang),
                        self.name(target_lang)
                    );
                    let w = senses.iter().map(|s| s.pos_label.chars().count()).max();
                    for s in senses {
                        let pos = pad(&s.pos_label, w.unwrap_or(0));
                        let ind = s
                            .indicator
                            .as_deref()
                            .map(|i| format!("{DIM}({i}){DIM:#}  "))
                            .unwrap_or_default();
                        let _ = writeln!(
                            o,
                            "  {DIM_ITALIC}{pos}{DIM_ITALIC:#}  {ind}{}",
                            translations_text(&s.translations)
                        );
                    }
                }
            }
        }
        if let Some(n) = &ov.notice {
            let _ = writeln!(o, "\n{REGISTER}{n}{REGISTER:#}");
        }
        if !ov.more.is_empty() {
            let _ = writeln!(o, "\n{DIM}More: {}{DIM:#}", ov.more.join("  "));
        }
        o
    }

    // ---- misc ---------------------------------------------------------------

    pub fn not_found(&self, query: &str) -> String {
        format!("{ERR}Not found:{ERR:#} no entry for “{query}”.")
    }

    /// "Did you mean: a, b?" (words once each); `None` when there are none.
    pub fn no_recording(&self, query: &str) -> String {
        format!("{ERR}No recording:{ERR:#} the pack has no pronunciation audio for “{query}”.")
    }

    pub fn did_you_mean(&self, s: &[qamus_core::Suggestion]) -> Option<String> {
        let mut words: Vec<&str> = Vec::new();
        for x in s {
            if !words.contains(&x.word.as_str()) {
                words.push(&x.word);
            }
        }
        (!words.is_empty()).then(|| format!("{DIM}Did you mean:{DIM:#} {}?", words.join(", ")))
    }

    pub fn stats(&self, s: &Stats) -> String {
        let mut o = String::new();
        let path = s
            .path
            .as_ref()
            .map_or("(in memory)".into(), |p| p.display().to_string());
        let _ = writeln!(
            o,
            "{BOLD}Cache{BOLD:#}     {path} {DIM}({}){DIM:#}",
            human_bytes(s.size_bytes)
        );
        let _ = writeln!(
            o,
            "{BOLD}Lookups{BOLD:#}   {} found, {} not found {DIM}({} expired){DIM:#}",
            s.lookups_found, s.lookups_not_found, s.lookups_expired
        );
        o
    }

    /// `qamus --about`. `packs` are `(file name, pack_meta)` of installed packs.
    pub fn about(
        &self,
        packs: &[(String, BTreeMap<String, String>)],
        packs_dir: Option<&Path>,
        cache_db: Option<&Path>,
    ) -> String {
        let mut o = String::new();
        let _ = writeln!(
            o,
            "{BOLD}qamus {}{BOLD:#}  English–French dictionary for the terminal",
            env!("CARGO_PKG_VERSION")
        );
        let _ = writeln!(
            o,
            "Code licence: {}  ·  {}",
            env!("CARGO_PKG_LICENSE"),
            env!("CARGO_PKG_REPOSITORY")
        );
        let _ = writeln!(o, "\n{HEADER}Installed data packs{HEADER:#}");
        if packs.is_empty() {
            let _ = writeln!(o, "  none: run `qamus data install en-fr`");
        }
        for (name, meta) in packs {
            let get = |k: &str| meta.get(k).map_or("?", String::as_str);
            let _ = writeln!(o, "  {BOLD}{name}{BOLD:#}  version {}", get("version"));
            let _ = writeln!(o, "    licence:     {}", get("license"));
            let _ = writeln!(o, "    attribution: {}", get("attribution"));
            if let Some(t) = meta.get("tatoeba_export") {
                let _ = writeln!(o, "    Tatoeba export: {t}");
            }
        }
        let _ = writeln!(o, "\n{HEADER}Credits{HEADER:#}");
        let _ = writeln!(
            o,
            "  Definitions and translations: Wiktionary contributors (CC BY-SA 4.0),\n  \
             extracted by Wiktextract / Kaikki: Tatu Ylonen, \"Wiktextract: Wiktionary as\n  \
             Machine-Readable Structured Data\", LREC 2022, pp. 1317-1325. https://kaikki.org"
        );
        let _ = writeln!(
            o,
            "  Example sentences: Tatoeba (https://tatoeba.org), CC BY 2.0 FR; each pair\n  \
             keeps its authors (see `--json`)."
        );
        let _ = writeln!(
            o,
            "  Pronunciation recordings (`--say`) are streamed from Wikimedia Commons on\n  \
             demand; each file's licence is on its Commons page (see the credit line)."
        );
        let _ = writeln!(o, "\n{HEADER}Paths{HEADER:#}");
        let show = |p: Option<&Path>| p.map_or("(unknown)".into(), |p| p.display().to_string());
        let _ = writeln!(o, "  packs: {}", show(packs_dir));
        let _ = writeln!(o, "  cache: {}", show(cache_db));
        o
    }
}

pub fn error(err: &anyhow::Error) -> String {
    format!("{ERR}error:{ERR:#} {}", error_text(err))
}

/// The error chain joined with ": ", skipping causes whose text the previous
/// message already contains (wrapper errors that print their source).
pub fn error_text(err: &anyhow::Error) -> String {
    let mut text = err.to_string();
    for cause in err.chain().skip(1) {
        let c = cause.to_string();
        if !text.contains(&c) {
            text.push_str(": ");
            text.push_str(&c);
        }
    }
    text
}

// ---- shared pieces -------------------------------------------------------------

fn headword_line(o: &mut String, headword: &str, prons: &[Pronunciation], audio: bool) {
    let ipa = ipa_text(prons);
    let note = if audio {
        format!("  {DIM}{SPEAKER}{DIM:#}")
    } else {
        String::new()
    };
    if ipa.is_empty() {
        let _ = writeln!(o, "{BOLD}{headword}{BOLD:#}{note}");
    } else {
        let _ = writeln!(o, "{BOLD}{headword}{BOLD:#}  {ipa}{note}");
    }
}

/// Marks an entry that has a recording (`--say`).
pub(crate) const SPEAKER: &str = "♪";

/// `| BrE x, AmE y |`; one transcription carrying both accents is shown once
/// without labels. Slashes are stripped. Empty when there is no IPA.
pub fn ipa_text(prons: &[Pronunciation]) -> String {
    let inner = ipa_inner(prons);
    if inner.is_empty() {
        inner
    } else {
        format!("| {inner} |")
    }
}

/// The transcriptions of `ipa_text` without the surrounding bars.
fn ipa_inner(prons: &[Pronunciation]) -> String {
    let mut parts: Vec<String> = Vec::new();
    for p in prons.iter().take(4) {
        let ipa = p.ipa.trim().trim_matches('/').trim();
        if ipa.is_empty() {
            continue;
        }
        let has = |a: &str| p.accents.iter().any(|x| x == a);
        let label = if has("BrE") && has("AmE") {
            String::new()
        } else {
            p.accents.join("/")
        };
        let item = if label.is_empty() {
            ipa.to_owned()
        } else {
            format!("{label} {ipa}")
        };
        if !parts.contains(&item) {
            parts.push(item);
        }
    }
    parts.join(", ")
}

fn match_note(o: &mut String, kind: MatchKind, query: &str, headword: &str) {
    if kind == MatchKind::Inflection && query != headword {
        let _ = writeln!(
            o,
            "{DIM}“{query}” is an inflected form of {headword}{DIM:#}"
        );
    }
}

/// `B  transitive verb  prét ran  pp run`; a blank line separates sections.
fn section_line(o: &mut String, index: usize, pos_label: &str, forms: &[Form], target: &str) {
    let letter = section_letter(index);
    if index > 0 {
        o.push('\n');
    }
    let _ = write!(o, "{LETTER}{letter}{LETTER:#}  {BOLD}{pos_label}{BOLD:#}");
    for (label, form) in verb_forms(forms, target) {
        let _ = write!(o, "  {DIM_ITALIC}{label}{DIM_ITALIC:#} {form}");
    }
    o.push('\n');
}

fn section_letter(i: usize) -> String {
    match u8::try_from(i).ok().filter(|&n| n < 26) {
        Some(n) => ((b'A' + n) as char).to_string(),
        None => (i + 1).to_string(),
    }
}

/// Labels of the past and past-participle forms, in the target language.
fn form_label(target: &str, past_participle: bool) -> &'static str {
    match (target, past_participle) {
        ("fr", false) => "prét",
        ("fr", true) => "pp",
        (_, false) => "past",
        (_, true) => "pp",
    }
}

/// Past and past participle only (the present participle is dropped). A form
/// the importer merged as past participle but flagged colloquial/nonstandard
/// ("ran") is the past tense. One form per label.
fn verb_forms(forms: &[Form], target: &str) -> Vec<(&'static str, String)> {
    let mut out: Vec<(&'static str, String)> = Vec::new();
    for f in forms {
        let has = |t: &str| f.tags.iter().any(|x| x == t);
        if !has("past") {
            continue;
        }
        let pp = has("participle") && !(has("colloquial") || has("nonstandard"));
        let label = form_label(target, pp);
        if !out.iter().any(|(l, _)| *l == label) {
            out.push((label, f.form.clone()));
        }
    }
    // Past first, then pp.
    out.sort_by_key(|(l, _)| *l == "pp");
    out
}

fn bilingual_senses(o: &mut String, sec: &BilingualSection) {
    let w = sec.senses.len().to_string().len();
    let indent = 2 + w + 2;
    for (i, s) in sec.senses.iter().enumerate() {
        let mut line = format!("  {DIM}{:>w$}{DIM:#}  ", i + 1);
        if let Some(ind) = &s.indicator {
            let _ = write!(line, "{DIM}({ind}){DIM:#}  ");
        }
        line.push_str(&translations_text(&s.translations));
        if !s.collocates.is_empty() {
            let _ = write!(line, "  {ITALIC}[{}]{ITALIC:#}", s.collocates.join(", "));
        }
        line.push_str(&labels_text(&sense_labels(s), &s.domains));
        line.push(';');
        if s.origin == Origin::ReverseGloss {
            let _ = write!(line, "  {DIM}(from French entry){DIM:#}");
        }
        let _ = writeln!(o, "{line}");
        for ex in s.examples.iter().take(MAX_EXAMPLES) {
            example(o, ex, indent);
        }
    }
}

/// The sense's labels plus those of its translations, deduplicated.
fn sense_labels(s: &BilingualSense) -> Vec<String> {
    let mut labels = s.labels.clone();
    for t in &s.translations {
        for l in &t.labels {
            if !labels.contains(l) {
                labels.push(l.clone());
            }
        }
    }
    labels
}

/// `course f, élan m (in sport)`, words bold, gender dim italic.
fn translations_text(items: &[TranslationItem]) -> String {
    items
        .iter()
        .map(|t| {
            let mut s = format!("{BOLD}{}{BOLD:#}", t.word);
            if let Some(g) = &t.gender {
                let _ = write!(s, " {DIM_ITALIC}{g}{DIM_ITALIC:#}");
            }
            if let Some(n) = &t.note {
                let _ = write!(s, " {DIM}({n}){DIM:#}");
            }
            s
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Register labels (one colour) then domains (another), each preceded by two spaces.
fn labels_text(labels: &[String], domains: &[String]) -> String {
    label_parts(labels, domains)
        .into_iter()
        .map(|(sep, text, style)| format!("{sep}{style}{text}{style:#}"))
        .collect()
}

/// `(separator, text, style)` of each label shown.
fn label_parts(labels: &[String], domains: &[String]) -> Vec<(&'static str, String, Style)> {
    let mut v = Vec::new();
    let is_region = |l: &&String| l.chars().next().is_some_and(char::is_uppercase);
    for l in labels.iter().filter(|l| !is_region(l)).take(MAX_LABELS) {
        v.push(("  ", l.clone(), REGISTER));
    }
    let regions: Vec<&String> = labels.iter().filter(is_region).collect();
    for l in regions.iter().take(MAX_REGIONS) {
        v.push(("  ", (*l).clone(), REGISTER));
    }
    if regions.len() > MAX_REGIONS {
        v.push((" ", "…".to_owned(), REGISTER));
    }
    for d in domains.iter().take(MAX_DOMAINS) {
        v.push(("  ", title_case(d), DOMAIN));
    }
    v
}

fn title_case(s: &str) -> String {
    s.split(' ')
        .map(|w| {
            let mut c = w.chars();
            match c.next() {
                Some(f) => f.to_uppercase().chain(c).collect::<String>(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// `▸ text` with the translation on the next line, dim.
fn example(o: &mut String, ex: &ExamplePair, indent: usize) {
    let pad = " ".repeat(indent);
    let tatoeba = if ex.source == ExampleSource::Tatoeba {
        format!(" {DIM}(Tatoeba){DIM:#}")
    } else {
        String::new()
    };
    let _ = writeln!(o, "{pad}▸ {}{tatoeba}", ex.text);
    if let Some(t) = &ex.translation {
        let _ = writeln!(o, "{pad}  {DIM}{t}{DIM:#}");
    }
}

fn definition_sense(o: &mut String, s: &DefinitionSense, label: &str, indent: usize, w: usize) {
    let pad = " ".repeat(indent);
    let mut line = format!("{pad}{DIM}{label:>w$}{DIM:#}  ");
    if let Some(q) = &s.qualifier {
        let _ = write!(line, "{DIM}({q}){DIM:#}  ");
    }
    line.push_str(&s.gloss);
    line.push_str(&labels_text(&s.labels, &s.domains));
    let _ = writeln!(o, "{line}");
    let text_indent = indent + w + 2;
    for ex in s.examples.iter().take(MAX_EXAMPLES) {
        example(o, ex, text_indent);
    }
    for (j, sub) in s.subsenses.iter().enumerate() {
        let l = match u8::try_from(j).ok().filter(|&n| n < 26) {
            Some(n) => ((b'a' + n) as char).to_string(),
            None => (j + 1).to_string(),
        };
        definition_sense(o, sub, &l, text_indent, 1);
    }
}

fn pad(s: &str, width: usize) -> String {
    format!("{s:<width$}")
}

/// The importer's attribution is a full notice; the footer only needs the
/// short form (the notice itself is in `--about` and `--json`).
fn pack_footer(attribution: &str) -> String {
    format!("{DIM}{}{DIM:#}", pack_footer_text(attribution))
}

fn pack_footer_text(attribution: &str) -> String {
    let short = if attribution.chars().count() <= 100 && !attribution.is_empty() {
        attribution.to_owned()
    } else {
        let mut parts = vec!["Wiktionary via Kaikki (CC BY-SA 4.0)"];
        if attribution.contains("Tatoeba") {
            parts.push("Tatoeba (CC BY 2.0 FR)");
        }
        parts.join(" · ")
    };
    format!("{short} · qamus --about")
}

fn rest_footer(p: &Provenance) -> String {
    format!("{DIM}{}{DIM:#}", rest_footer_text(p))
}

fn rest_footer_text(p: &Provenance) -> String {
    let age = human_age(now_unix().saturating_sub(p.fetched_at));
    let freshness = match (p.cached, p.stale) {
        (_, true) => format!("offline — showing cached copy from {age} ago"),
        (true, false) => format!("cached {age} ago"),
        (false, _) => "fetched just now".into(),
    };
    format!("Source: en.wiktionary.org (CC BY-SA 4.0) · {freshness}")
}

fn human_age(secs: i64) -> String {
    match secs {
        s if s < 60 => "moments".into(),
        s if s < 3600 => format!("{} min", s / 60),
        s if s < 86_400 => format!("{} h", s / 3600),
        s => format!("{} d", s / 86_400),
    }
}

pub fn human_bytes(b: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KiB", "MiB", "GiB"];
    let mut v = b as f64;
    let mut u = 0;
    while v >= 1024.0 && u < UNITS.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    if u == 0 {
        format!("{b} B")
    } else {
        format!("{v:.1} {}", UNITS[u])
    }
}
