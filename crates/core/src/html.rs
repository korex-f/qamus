//! Convert Wiktionary definition HTML into clean text.
//!
//! The REST API returns Parsoid HTML fragments: `<a>` links, empty
//! `usage-label-sense` spans, category `<link>`s, entity spans, and sometimes
//! a nested `<ol><li>` list of sub-senses. This is a small purpose-built
//! tokenizer, not a general HTML parser: it keeps text, decodes entities,
//! drops tags, and splits top-level list items into sub-senses.

/// A definition split into its main text and sub-senses.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Cleaned {
    pub text: String,
    pub subsenses: Vec<String>,
}

/// Strip all markup and return clean single-line text. Lists are flattened.
pub fn to_text(html: &str) -> String {
    let c = clean_definition(html);
    let mut parts = vec![c.text];
    parts.extend(c.subsenses);
    parts.retain(|p| !p.is_empty());
    parts.join("; ")
}

/// Strip markup, keeping first-level `<li>` items as separate sub-senses.
/// Deeper list items are folded into their first-level parent with `; `.
pub fn clean_definition(html: &str) -> Cleaned {
    let mut main = String::new();
    let mut items: Vec<String> = Vec::new();
    let mut list_depth = 0usize;
    let mut li_depth = 0usize;
    let mut skip_until: Option<&'static str> = None;

    let mut rest = html;
    while !rest.is_empty() {
        let Some(lt) = rest.find('<') else {
            push_text(rest, skip_until, li_depth, &mut main, &mut items);
            break;
        };
        push_text(&rest[..lt], skip_until, li_depth, &mut main, &mut items);
        rest = &rest[lt..];

        if let Some(after) = rest.strip_prefix("<!--") {
            rest = after.find("-->").map_or("", |i| &after[i + 3..]);
            continue;
        }
        let Some(gt) = rest.find('>') else {
            // Stray '<': treat as text.
            push_text(rest, skip_until, li_depth, &mut main, &mut items);
            break;
        };
        let tag = &rest[1..gt];
        rest = &rest[gt + 1..];

        let closing = tag.starts_with('/');
        let name: String = tag
            .trim_start_matches('/')
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric())
            .collect::<String>()
            .to_ascii_lowercase();

        if let Some(until) = skip_until {
            if closing && name == until {
                skip_until = None;
            }
            continue;
        }

        match (name.as_str(), closing) {
            ("style" | "script", false) => {
                skip_until = Some(if name == "style" { "style" } else { "script" });
            }
            ("ol" | "ul" | "dl", false) => list_depth += 1,
            ("ol" | "ul" | "dl", true) => list_depth = list_depth.saturating_sub(1),
            ("li" | "dd", false) => {
                li_depth += 1;
                if li_depth == 1 && list_depth <= 1 {
                    items.push(String::new());
                } else if let Some(last) = items.last_mut() {
                    let trimmed = last.trim_end();
                    let trimmed = trimmed.strip_suffix('.').unwrap_or(trimmed);
                    *last = format!("{trimmed}; ");
                }
            }
            ("li" | "dd", true) => li_depth = li_depth.saturating_sub(1),
            ("br" | "p" | "div", _) => {
                push_text(" ", None, li_depth, &mut main, &mut items);
            }
            _ => {}
        }
    }

    Cleaned {
        text: collapse(&main),
        subsenses: items
            .iter()
            .map(|s| collapse(s.trim_start_matches(';')))
            .filter(|s| !s.is_empty())
            .collect(),
    }
}

fn push_text(
    raw: &str,
    skip: Option<&str>,
    li_depth: usize,
    main: &mut String,
    items: &mut [String],
) {
    if skip.is_some() || raw.is_empty() {
        return;
    }
    let text = decode_entities(raw);
    match (li_depth, items.last_mut()) {
        (d, Some(last)) if d > 0 => last.push_str(&text),
        _ => main.push_str(&text),
    }
}

/// Collapse whitespace runs, tidy spaces before punctuation, trim.
fn collapse(s: &str) -> String {
    let joined = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out = String::with_capacity(joined.len());
    for c in joined.chars() {
        if matches!(c, ',' | ';' | '.' | ':' | ')' | '!' | '?') && out.ends_with(' ') {
            out.pop();
        }
        out.push(c);
    }
    out.replace("( ", "(")
        .trim()
        .trim_end_matches([';', ','])
        .trim()
        .to_owned()
}

/// Decode the HTML entities Parsoid emits: named basics and numeric refs.
pub fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_owned();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        rest = &rest[amp..];
        let decoded = rest.find(';').filter(|&semi| semi <= 10).and_then(|semi| {
            let ent = &rest[1..semi];
            let ch = match ent {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "nbsp" => Some(' '),
                "ndash" => Some('–'),
                "mdash" => Some('—'),
                _ => ent
                    .strip_prefix("#x")
                    .or_else(|| ent.strip_prefix("#X"))
                    .and_then(|h| u32::from_str_radix(h, 16).ok())
                    .or_else(|| ent.strip_prefix('#').and_then(|d| d.parse().ok()))
                    .and_then(char::from_u32),
            }?;
            Some((ch, semi))
        });
        match decoded {
            Some((ch, semi)) => {
                out.push(ch);
                rest = &rest[semi + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unwraps_links() {
        let html = r#"<a rel="mw:WikiLink" href="/wiki/house" title="house">house</a> (building intended to be lived in)"#;
        assert_eq!(to_text(html), "house (building intended to be lived in)");
    }

    #[test]
    fn drops_empty_spans_and_category_links() {
        let html = "<a rel=\"mw:WikiLink\" href=\"/wiki/book\" title=\"book\">book</a>\n\n<span class=\"mw-empty-elt\" about=\"#mwt6\" typeof=\"mw:Transclusion\"><link rel=\"mw:PageProp/Category\" href=\"./Category:arq:Books#كتاب\"></span>";
        assert_eq!(to_text(html), "book");
        let html = r##"<span class="usage-label-sense" about="#mwt31" typeof="mw:Transclusion"></span> <a href="/wiki/in-house">in-house</a>"##;
        assert_eq!(to_text(html), "in-house");
    }

    #[test]
    fn keeps_entity_span_text_and_bold() {
        let html =
            r#"<b>Run</b>, and you might still catch the train<span typeof="mw:Entity">!</span>"#;
        assert_eq!(to_text(html), "Run, and you might still catch the train!");
    }

    #[test]
    fn decodes_entities() {
        assert_eq!(
            decode_entities("a &amp; b &lt;c&gt; &#39;d&#39; &#x2014; &foo; &"),
            "a & b <c> 'd' — &foo; &"
        );
    }

    #[test]
    fn splits_sublist_into_subsenses() {
        let html = r#"To move <a href="/wiki/swiftly">swiftly</a>.
<ol><li><span class="usage-label-sense"></span> To <a>move</a> forward quickly upon two feet.</li><li>To go at a fast pace.<ol><li>nested detail</li></ol></li></ol>"#;
        let c = clean_definition(html);
        assert_eq!(c.text, "To move swiftly.");
        assert_eq!(
            c.subsenses,
            vec![
                "To move forward quickly upon two feet.",
                "To go at a fast pace; nested detail"
            ]
        );
    }

    #[test]
    fn empty_definition_is_empty() {
        assert_eq!(clean_definition(""), Cleaned::default());
        assert_eq!(to_text("<span></span>  "), "");
    }

    #[test]
    fn tidies_spaces_before_punctuation() {
        assert_eq!(
            to_text("<a>first-rate</a> , <a>top-notch</a>"),
            "first-rate, top-notch"
        );
    }

    #[test]
    fn skips_comments_and_style() {
        assert_eq!(to_text("a<!-- hidden -->b<style>.x{}</style>c"), "abc");
    }
}
