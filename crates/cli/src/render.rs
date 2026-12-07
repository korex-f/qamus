//! Human-readable terminal output. Pure formatting: takes core results,
//! returns strings with ANSI styles (anstream strips them when needed).

use std::fmt::Write;

use anstyle::{AnsiColor, Style};
use qamus_core::cache::now_unix;
use qamus_core::{
    LangCode, LookupResult, MatchKind, Provenance, Sense, Stats, lang_name, native_name,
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

pub struct Renderer;

impl Renderer {
    pub fn lookup(&self, res: &LookupResult, max_examples: usize) -> String {
        let mut o = String::new();
        let _ = writeln!(o, "{HEADWORD}{}{HEADWORD:#}", res.resolved);
        if let Some(note) = match_note(res.match_kind, &res.query) {
            let _ = writeln!(o, "{NOTE}{}{NOTE:#}", note);
        }
        for section in &res.languages {
            let _ = writeln!(o);
            let _ = writeln!(o, "{LANG}{}{LANG:#}", lang_header(&section.code));
            for entry in &section.entries {
                let _ = writeln!(o, "  {POS}{}{POS:#}", entry.pos_label.to_lowercase());
                for (i, sense) in entry.senses.iter().enumerate() {
                    self.sense(&mut o, sense, &format!("{}.", i + 1), 4, max_examples);
                }
            }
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
            let _ = writeln!(o, "{pad}{NUM}{label}{NUM:#} {tags}{}", s.gloss);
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
            let _ = write!(o, "{text_pad}{EXAMPLE}“{}”{EXAMPLE:#}", ex.text);
            if let Some(tr) = &ex.translation {
                let _ = write!(o, " {DIM}— {}{DIM:#}", tr);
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

    pub fn not_found(&self, query: &str, langs: &[LangCode]) -> String {
        let langs: Vec<String> = langs.iter().map(display_name).collect();
        format!(
            "{ERR}Not found:{ERR:#} no {} entry for “{query}” on Wiktionary.",
            langs.join(", ")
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
        o
    }
}

pub fn error(err: &anyhow::Error) -> String {
    format!("{ERR}error:{ERR:#} {err:#}")
}

fn match_note(kind: MatchKind, query: &str) -> Option<String> {
    match kind {
        MatchKind::Exact => None,
        MatchKind::Lowercased => Some(format!("(searched “{query}” in lowercase)")),
        MatchKind::DiacriticsStripped => Some(format!("(searched “{query}” without diacritics)")),
        MatchKind::Inflection => Some(format!("(“{query}” is an inflected form)")),
    }
}

/// English name from the built-in table, or the code itself.
fn display_name(code: &LangCode) -> String {
    lang_name(code).unwrap_or(code.as_str()).to_owned()
}

fn lang_header(code: &LangCode) -> String {
    let name = display_name(code);
    match native_name(code) {
        Some(native) if native != name => format!("{name} · {native}"),
        _ => name,
    }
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
