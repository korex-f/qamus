//! Human-readable terminal output. Pure formatting: takes core results,
//! returns strings with ANSI styles (anstream strips them when needed).

use std::fmt::Write;

use anstyle::{AnsiColor, Style};
use qamus_core::bidi::isolate_rtl;
use qamus_core::cache::now_unix;
use qamus_core::{
    Lang, LookupResult, MatchKind, Provenance, Sense, Stats, TranslateResult, Translation,
};

const HEADWORD: Style = Style::new().bold().underline();
const LANG: Style = Style::new()
    .bold()
    .fg_color(Some(anstyle::Color::Ansi(AnsiColor::Cyan)));
const POS: Style = Style::new()
    .italic()
    .fg_color(Some(anstyle::Color::Ansi(AnsiColor::Yellow)));
const NUM: Style = Style::new().dimmed();
const EXAMPLE: Style = Style::new().italic();
const DIM: Style = Style::new().dimmed();
const NOTE: Style = Style::new().fg_color(Some(anstyle::Color::Ansi(AnsiColor::Magenta)));
const ERR: Style = Style::new()
    .bold()
    .fg_color(Some(anstyle::Color::Ansi(AnsiColor::Red)));
const WORD: Style = Style::new().bold();

pub struct Renderer {
    /// Wrap Arabic runs in FSI/PDI isolates.
    pub bidi: bool,
}

impl Renderer {
    fn t(&self, s: &str) -> String {
        if self.bidi {
            isolate_rtl(s)
        } else {
            s.to_owned()
        }
    }

    pub fn lookup(&self, res: &LookupResult, max_examples: usize) -> String {
        let mut o = String::new();
        let _ = writeln!(o, "{HEADWORD}{}{HEADWORD:#}", self.t(&res.resolved));
        if let Some(note) = match_note(res.match_kind, &res.query) {
            let _ = writeln!(o, "{NOTE}{}{NOTE:#}", self.t(&note));
        }
        for section in &res.languages {
            let _ = writeln!(o);
            let _ = writeln!(o, "{LANG}{}{LANG:#}", lang_header(section.code));
            for entry in &section.entries {
                let _ = writeln!(o, "  {POS}{}{POS:#}", entry.pos_label.to_lowercase());
                for (i, sense) in entry.senses.iter().enumerate() {
                    self.sense(&mut o, sense, &format!("{}.", i + 1), 4, max_examples);
                }
            }
        }
        if let Some(tr) = &res.translations {
            let _ = writeln!(o);
            let _ = writeln!(
                o,
                "{LANG}Translations{LANG:#} {DIM}→ {}{DIM:#}",
                names(&tr.targets)
            );
            self.groups(&mut o, tr, 2);
        }
        let _ = writeln!(o);
        let _ = writeln!(o, "{}", footer(&res.provenance));
        o
    }

    fn sense(&self, o: &mut String, s: &Sense, label: &str, indent: usize, max_examples: usize) {
        let pad = " ".repeat(indent);
        let text_pad = " ".repeat(indent + label.chars().count() + 1);
        if s.gloss.is_empty() {
            let _ = writeln!(o, "{pad}{NUM}{label}{NUM:#}");
        } else {
            let tags = if s.tags.is_empty() {
                String::new()
            } else {
                format!("{DIM}({}){DIM:#} ", s.tags.join(", "))
            };
            let _ = writeln!(o, "{pad}{NUM}{label}{NUM:#} {tags}{}", self.t(&s.gloss));
        }
        for (j, sub) in s.subsenses.iter().enumerate() {
            self.sense(
                o,
                sub,
                &letter(j),
                indent + label.chars().count() + 1,
                max_examples,
            );
        }
        for ex in s.examples.iter().take(max_examples) {
            let _ = write!(o, "{text_pad}{EXAMPLE}“{}”{EXAMPLE:#}", self.t(&ex.text));
            if let Some(tr) = &ex.translation {
                let _ = write!(o, " {DIM}— {}{DIM:#}", self.t(tr));
            }
            let _ = writeln!(o);
        }
        let hidden = s.examples.len().saturating_sub(max_examples);
        if hidden > 0 && max_examples > 0 {
            let _ = writeln!(
                o,
                "{text_pad}{DIM}+{hidden} more example{}{DIM:#}",
                if hidden == 1 { "" } else { "s" }
            );
        }
    }

    pub fn translate(&self, res: &TranslateResult) -> String {
        let mut o = String::new();
        let _ = writeln!(
            o,
            "{HEADWORD}{}{HEADWORD:#} {DIM}→ {}{DIM:#}",
            self.t(&res.resolved),
            names(&res.targets)
        );
        if let Some(note) = match_note(res.match_kind, &res.query) {
            let _ = writeln!(o, "{NOTE}{}{NOTE:#}", self.t(&note));
        }
        self.groups(&mut o, res, 0);
        let _ = writeln!(o);
        let _ = writeln!(o, "{}", footer(&res.provenance));
        o
    }

    fn groups(&self, o: &mut String, res: &TranslateResult, indent: usize) {
        let pad = " ".repeat(indent);
        let mut last_pos: Option<&str> = None;
        for g in &res.groups {
            if last_pos != Some(g.pos_label.as_str()) {
                let _ = writeln!(o);
                let _ = writeln!(o, "{pad}{POS}{}{POS:#}", g.pos_label.to_lowercase());
                last_pos = Some(&g.pos_label);
            }
            let sense = g.sense.as_deref().unwrap_or("(general)");
            let _ = writeln!(o, "{pad}  {}", self.t(sense));
            for lang in &res.targets {
                let items: Vec<String> = g
                    .translations
                    .iter()
                    .filter(|t| t.lang == *lang)
                    .map(|t| self.translation(t))
                    .collect();
                if !items.is_empty() {
                    let _ = writeln!(
                        o,
                        "{pad}    {NUM}{}{NUM:#}  {}",
                        lang.code(),
                        items.join(", ")
                    );
                }
            }
            if !g.see.is_empty() {
                let label = if g.translations.is_empty() {
                    "see"
                } else {
                    "see also"
                };
                let _ = writeln!(o, "{pad}    {DIM}{label}: {}{DIM:#}", g.see.join(", "));
            }
        }
    }

    fn translation(&self, t: &Translation) -> String {
        let shown = t.alt.as_deref().unwrap_or(&t.word);
        let mut s = format!("{WORD}{}{WORD:#}", self.t(shown));
        if let Some(g) = &t.gender {
            let _ = write!(s, " {DIM}{g}{DIM:#}");
        }
        if let Some(r) = &t.roman {
            let _ = write!(s, " {DIM}({r}){DIM:#}");
        }
        s
    }

    pub fn not_found(&self, query: &str, langs: &str, folded: bool) -> String {
        let mut s = format!(
            "{ERR}Not found:{ERR:#} no {langs} entry for “{}” on Wiktionary.",
            self.t(query)
        );
        if qamus_core::normalize::contains_arabic(query) && !folded {
            let _ = write!(
                s,
                "\n{DIM}Hint: try --fold to match أ/إ/آ, ى and ة variants.{DIM:#}"
            );
        }
        s
    }

    pub fn no_translations(&self, query: &str, langs: &str) -> String {
        format!(
            "{ERR}Not found:{ERR:#} no {langs} translations for English “{}” on Wiktionary.\n\
             {DIM}Translations are listed on English entries; try `qamus {}` for definitions.{DIM:#}",
            self.t(query),
            self.t(query)
        )
    }

    pub fn stats(&self, s: &Stats) -> String {
        let mut o = String::new();
        let path = s
            .path
            .as_ref()
            .map_or("(in memory)".into(), |p| p.display().to_string());
        let _ = writeln!(
            o,
            "{WORD}Cache{WORD:#}     {path} {DIM}({}){DIM:#}",
            human_bytes(s.size_bytes)
        );
        let _ = writeln!(
            o,
            "{WORD}Lookups{WORD:#}   {} found, {} not found {DIM}({} expired){DIM:#}",
            s.lookups_found, s.lookups_not_found, s.lookups_expired
        );
        let _ = writeln!(
            o,
            "{WORD}Rows{WORD:#}      {} entries · {} senses · {} examples · {} translations",
            s.entries, s.senses, s.examples, s.translations
        );
        for src in &s.sources {
            let _ = writeln!(
                o,
                "{WORD}Source{WORD:#}    {} {DIM}({}, {} entries){DIM:#}",
                src.name, src.kind, src.entries
            );
        }
        o
    }
}

pub fn error(err: &anyhow::Error) -> String {
    format!("{ERR}error:{ERR:#} {err:#}")
}

fn match_note(kind: MatchKind, query: &str) -> Option<String> {
    match kind {
        MatchKind::Exact => None,
        MatchKind::DiacriticsStripped => Some(format!("(searched “{query}” without diacritics)")),
        MatchKind::Lowercased => Some(format!("(searched “{query}” in lowercase)")),
        MatchKind::Folded => Some(format!("(searched “{query}” with Arabic letter folding)")),
    }
}

fn lang_header(lang: Lang) -> String {
    if lang.name() == lang.native_name() {
        lang.name().to_owned()
    } else {
        format!("{} · {}", lang.name(), lang.native_name())
    }
}

fn names(langs: &[Lang]) -> String {
    langs
        .iter()
        .map(|l| l.name())
        .collect::<Vec<_>>()
        .join(", ")
}

fn letter(i: usize) -> String {
    match u8::try_from(i).ok().filter(|&n| n < 26) {
        Some(n) => format!("{}.", (b'a' + n) as char),
        None => format!("{}.", i + 1),
    }
}

fn footer(p: &Provenance) -> String {
    let age = human_age(now_unix().saturating_sub(p.fetched_at));
    let freshness = match (p.cached, p.stale) {
        (_, true) => format!("offline — showing cached copy from {age} ago"),
        (true, false) => format!("cached {age} ago"),
        (false, _) => "fetched just now".into(),
    };
    format!("{DIM}Source: en.wiktionary.org (CC BY-SA 4.0) · {freshness}{DIM:#}")
}

fn human_age(secs: i64) -> String {
    match secs {
        s if s < 60 => "moments".into(),
        s if s < 3600 => format!("{} min", s / 60),
        s if s < 86_400 => format!("{} h", s / 3600),
        s => format!("{} d", s / 86_400),
    }
}

fn human_bytes(b: u64) -> String {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_then_numbers() {
        assert_eq!(letter(0), "a.");
        assert_eq!(letter(25), "z.");
        assert_eq!(letter(26), "27.");
    }

    #[test]
    fn sizes_and_ages() {
        assert_eq!(human_bytes(512), "512 B");
        assert_eq!(human_bytes(1536), "1.5 KiB");
        assert_eq!(human_age(7200), "2 h");
    }
}
