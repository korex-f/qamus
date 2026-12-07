//! Extract translation tables from English Wiktionary wikitext.
//!
//! The REST definition endpoint has no translations; they live in the page
//! source as `{{trans-top|gloss}}` … `{{t+|fr|courir}}` … `{{trans-bottom}}`
//! blocks under `====Translations====` headings in the `==English==` section.
//! Large entries move a POS's table to the `{word}/translations` subpage and
//! leave `{{see translation subpage|Verb}}` behind.

use std::collections::HashMap;

use crate::model::{Lang, Translation, TranslationGroup, normalize_pos};

/// One unit of a parsed translations section.
#[derive(Debug, Clone, PartialEq)]
pub enum Block {
    Group(TranslationGroup),
    /// The table for this POS label lives on the `/translations` subpage.
    Subpage {
        pos_label: String,
    },
}

/// Headings that start a part-of-speech section.
const POS_HEADINGS: &[&str] = &[
    "Noun",
    "Proper noun",
    "Verb",
    "Adjective",
    "Adverb",
    "Pronoun",
    "Preposition",
    "Postposition",
    "Conjunction",
    "Interjection",
    "Determiner",
    "Article",
    "Numeral",
    "Particle",
    "Prefix",
    "Suffix",
    "Phrase",
    "Prepositional phrase",
    "Proverb",
    "Idiom",
    "Contraction",
    "Symbol",
    "Letter",
];

const TRANSLATION_TEMPLATES: &[&str] = &["t", "t+", "tt", "tt+", "t-check", "t+check"];

/// Pull the page wikitext out of an action-API `query&prop=revisions` response.
/// `Ok(None)` when the page is missing.
pub fn extract_wikitext(api_json: &str) -> Result<Option<String>, serde_json::Error> {
    let v: serde_json::Value = serde_json::from_str(api_json)?;
    let Some(page) = v.pointer("/query/pages/0") else {
        return Ok(None);
    };
    if page.get("missing").is_some() || page.get("invalid").is_some() {
        return Ok(None);
    }
    Ok(page
        .pointer("/revisions/0/slots/main/content")
        .and_then(|c| c.as_str())
        .map(str::to_owned))
}

/// Parse the `==English==` section's translation tables.
pub fn parse_translations(wikitext: &str) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut in_english = false;
    let mut pos_label: Option<String> = None;
    let mut in_translations = false;
    let mut current: Option<TranslationGroup> = None;
    let mut skipping = false; // inside {{checktrans-top}} (unverified)

    for line in wikitext.lines() {
        let trimmed = line.trim();

        if let Some((level, title)) = heading(trimmed) {
            if level == 2 {
                if in_english {
                    break; // left the English section
                }
                in_english = title == "English";
                continue;
            }
            if !in_english {
                continue;
            }
            flush(&mut current, &mut blocks);
            skipping = false;
            in_translations = title == "Translations";
            if POS_HEADINGS.contains(&title.as_str()) {
                pos_label = Some(title);
            }
            continue;
        }
        if !in_english || !in_translations {
            continue;
        }
        let Some(pos) = pos_label.clone() else {
            continue;
        };

        for tpl in templates(trimmed) {
            match tpl.name.as_str() {
                "see translation subpage" => {
                    let label = tpl
                        .positional
                        .first()
                        .cloned()
                        .unwrap_or_else(|| pos.clone());
                    blocks.push(Block::Subpage { pos_label: label });
                }
                "trans-top" => {
                    flush(&mut current, &mut blocks);
                    skipping = false;
                    current = Some(group(&pos, tpl.positional.first().cloned(), Vec::new()));
                }
                "trans-top-see" => {
                    flush(&mut current, &mut blocks);
                    skipping = false;
                    let mut p = tpl.positional.into_iter();
                    let sense = p.next();
                    let see: Vec<String> = p.collect();
                    let see = if see.is_empty() {
                        sense.iter().cloned().collect()
                    } else {
                        see
                    };
                    current = Some(group(&pos, sense, see));
                }
                "trans-see" => {
                    flush(&mut current, &mut blocks);
                    let mut p = tpl.positional.into_iter();
                    let sense = p.next();
                    let see: Vec<String> = p.collect();
                    let see = if see.is_empty() {
                        sense.iter().cloned().collect()
                    } else {
                        see
                    };
                    blocks.push(Block::Group(group(&pos, sense, see)));
                }
                "checktrans-top" => {
                    flush(&mut current, &mut blocks);
                    skipping = true;
                }
                "trans-bottom" => {
                    flush(&mut current, &mut blocks);
                    skipping = false;
                }
                name if TRANSLATION_TEMPLATES.contains(&name) && !skipping => {
                    if let Some(t) = translation(&tpl) {
                        current
                            .get_or_insert_with(|| group(&pos, None, Vec::new()))
                            .translations
                            .push(t);
                    }
                }
                _ => {}
            }
        }
    }
    flush(&mut current, &mut blocks);
    blocks
}

fn group(pos_label: &str, sense: Option<String>, see: Vec<String>) -> TranslationGroup {
    TranslationGroup {
        pos: normalize_pos(pos_label),
        pos_label: pos_label.to_owned(),
        sense: sense
            .map(|s| strip_wiki_markup(&s))
            .filter(|s| !s.is_empty()),
        translations: Vec::new(),
        see: see
            .iter()
            .map(|s| strip_wiki_markup(s))
            .filter(|s| !s.is_empty())
            .collect(),
    }
}

fn flush(current: &mut Option<TranslationGroup>, blocks: &mut Vec<Block>) {
    if let Some(g) = current.take()
        && (!g.translations.is_empty() || !g.see.is_empty())
    {
        blocks.push(Block::Group(g));
    }
}

fn translation(tpl: &Template) -> Option<Translation> {
    let lang = Lang::from_code(tpl.positional.first()?)?;
    // Only keep exact language codes: `ar`, not `arz`/`apc` (from_code is strict on codes).
    if tpl.positional[0].trim() != lang.code() {
        return None;
    }
    let word = strip_wiki_markup(tpl.positional.get(1)?);
    if word.is_empty() {
        return None;
    }
    let gender = {
        let mut g: Vec<String> = tpl.positional.iter().skip(2).cloned().collect();
        if let Some(named) = tpl.named.get("g") {
            g.insert(0, named.clone());
        }
        g.retain(|s| !s.is_empty());
        (!g.is_empty()).then(|| g.join(", "))
    };
    let nonempty = |k: &str| {
        tpl.named
            .get(k)
            .map(|v| strip_wiki_markup(v))
            .filter(|v| !v.is_empty())
    };
    Some(Translation {
        lang,
        alt: nonempty("alt").filter(|a| *a != word),
        roman: nonempty("tr"),
        word,
        gender,
    })
}

/// `===Verb===` → (3, "Verb").
fn heading(line: &str) -> Option<(usize, String)> {
    if !line.starts_with("==") || !line.ends_with("==") {
        return None;
    }
    let level = line.chars().take_while(|&c| c == '=').count();
    let trailing = line.chars().rev().take_while(|&c| c == '=').count();
    let level = level.min(trailing);
    if line.len() <= level * 2 {
        return None;
    }
    Some((level, line[level..line.len() - level].trim().to_owned()))
}

/// Remove `[[link|label]]`, `'''bold'''` and `''italic''` markup.
pub fn strip_wiki_markup(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(start) = rest.find("[[") {
        out.push_str(&rest[..start]);
        let inner_start = &rest[start + 2..];
        match inner_start.find("]]") {
            Some(end) => {
                let inner = &inner_start[..end];
                out.push_str(inner.rsplit('|').next().unwrap_or(inner));
                rest = &inner_start[end + 2..];
            }
            None => {
                out.push_str(&rest[start..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out.replace("'''", "").replace("''", "").trim().to_owned()
}

#[derive(Debug, Clone, PartialEq)]
struct Template {
    name: String,
    positional: Vec<String>,
    named: HashMap<String, String>,
}

/// Find top-level `{{…}}` templates in a line, with their parameters.
fn templates(line: &str) -> Vec<Template> {
    let mut out = Vec::new();
    let bytes = line.as_bytes();
    let mut i = 0;
    while i + 1 < bytes.len() {
        if bytes[i] == b'{' && bytes[i + 1] == b'{' {
            let start = i + 2;
            let mut depth = 1;
            let mut j = start;
            while j + 1 < bytes.len() && depth > 0 {
                if bytes[j] == b'{' && bytes[j + 1] == b'{' {
                    depth += 1;
                    j += 2;
                } else if bytes[j] == b'}' && bytes[j + 1] == b'}' {
                    depth -= 1;
                    j += 2;
                } else {
                    j += 1;
                }
            }
            if depth != 0 {
                break;
            }
            out.push(parse_template(&line[start..j - 2]));
            i = j;
        } else {
            i += 1;
        }
    }
    out
}

fn parse_template(body: &str) -> Template {
    // Split on '|' outside nested {{ }} and [[ ]].
    let mut parts = Vec::new();
    let mut depth = 0i32;
    let mut last = 0;
    let b = body.as_bytes();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'{' | b'[' if i + 1 < b.len() && b[i + 1] == b[i] => {
                depth += 1;
                i += 2;
                continue;
            }
            b'}' | b']' if i + 1 < b.len() && b[i + 1] == b[i] => {
                depth -= 1;
                i += 2;
                continue;
            }
            b'|' if depth == 0 => {
                parts.push(&body[last..i]);
                last = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    parts.push(&body[last..]);

    let name = parts[0].trim().to_lowercase();
    let mut positional = Vec::new();
    let mut named = HashMap::new();
    for p in &parts[1..] {
        match p.split_once('=') {
            Some((k, v)) if !k.contains("[[") && !k.trim().is_empty() && !k.contains('{') => {
                named.insert(k.trim().to_owned(), v.trim().to_owned());
            }
            _ => positional.push(p.trim().to_owned()),
        }
    }
    Template {
        name,
        positional,
        named,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn groups(blocks: &[Block]) -> Vec<&TranslationGroup> {
        blocks
            .iter()
            .filter_map(|b| match b {
                Block::Group(g) => Some(g),
                Block::Subpage { .. } => None,
            })
            .collect()
    }

    const SAMPLE: &str = "\
==English==
===Verb===
# to move
====Translations====
{{trans-top|to move quickly on two feet}}
* Arabic: {{t+|ar|رَكَضَ|tr=rakaḍa}}, {{t+|ar|جَرَى}}
*: Egyptian Arabic: {{t|arz|جرى}}
*: Kazakh in Arabic script: {{t|kk|اعۋ}}
* French: {{t+|fr|courir}}, {{t+|fr|écouler|alt=s'écouler}}
* German: {{t+|de|laufen}}
{{trans-bottom}}
{{trans-top-see|to be in charge of|direct|manage}}
* French: {{t+|fr|diriger}}
{{trans-bottom}}
{{checktrans-top}}
* French: {{t|fr|unchecked}}
{{trans-bottom}}
===Noun===
====Translations====
{{see translation subpage|Noun}}
=====Translations=====
{{trans-see|genre of music|house music}}
==French==
===Noun===
====Translations====
{{trans-top|x}}
* French: {{t|fr|should-not-appear}}
{{trans-bottom}}
";

    #[test]
    fn parses_groups_pos_and_filters_languages() {
        let blocks = parse_translations(SAMPLE);
        let g = groups(&blocks);
        assert_eq!(g.len(), 3);

        assert_eq!(g[0].pos, "verb");
        assert_eq!(g[0].sense.as_deref(), Some("to move quickly on two feet"));
        let words: Vec<(&str, &str)> = g[0]
            .translations
            .iter()
            .map(|t| (t.lang.code(), t.word.as_str()))
            .collect();
        assert_eq!(
            words,
            vec![
                ("ar", "رَكَضَ"),
                ("ar", "جَرَى"),
                ("fr", "courir"),
                ("fr", "écouler")
            ]
        );
        assert_eq!(g[0].translations[0].roman.as_deref(), Some("rakaḍa"));
        assert_eq!(g[0].translations[3].alt.as_deref(), Some("s'écouler"));

        assert_eq!(g[1].see, vec!["direct", "manage"]);
        assert_eq!(g[1].translations[0].word, "diriger");

        assert_eq!(g[2].pos, "noun");
        assert_eq!(g[2].see, vec!["house music"]);
        assert!(g[2].translations.is_empty());
    }

    #[test]
    fn records_subpage_marker_and_skips_unchecked() {
        let blocks = parse_translations(SAMPLE);
        assert!(blocks.contains(&Block::Subpage {
            pos_label: "Noun".into()
        }));
        assert!(
            !groups(&blocks)
                .iter()
                .any(|g| g.translations.iter().any(|t| t.word == "unchecked"))
        );
    }

    #[test]
    fn template_parsing_handles_nesting_and_links() {
        let t = templates("* French: {{t+|fr|[[faire]] [[boire]]|g=m}} and {{q|rare}}");
        assert_eq!(t.len(), 2);
        assert_eq!(t[0].positional, vec!["fr", "[[faire]] [[boire]]"]);
        assert_eq!(t[0].named["g"], "m");
        assert_eq!(strip_wiki_markup(&t[0].positional[1]), "faire boire");
        assert_eq!(strip_wiki_markup("[[w:Foo|bar]] '''x'''"), "bar x");
    }

    #[test]
    fn gender_from_positional_params() {
        let t = &templates("{{t+|fr|maison|f}}")[0];
        assert_eq!(translation(t).unwrap().gender.as_deref(), Some("f"));
    }
}
