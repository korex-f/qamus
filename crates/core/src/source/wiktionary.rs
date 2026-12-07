//! English Wiktionary as an online source.
//!
//! * Definitions: REST `GET /api/rest_v1/page/definition/{title}`, a JSON
//!   object keyed by language code, each holding `{partOfSpeech, language,
//!   definitions: [{definition, examples?, parsedExamples?}]}` with HTML
//!   strings. 404 = no page. Unkeyed languages (dialects, …) are under
//!   `other` and ignored.
//!
//! Only the language keys passed to [`WiktionarySource::new`] are read.

use std::collections::HashMap;
use std::time::Duration;

use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use serde::Deserialize;

use super::{Source, SourceError, SourceKind};
use crate::html;
use crate::model::{Entry, Example, LangCode, Sense, normalize_pos};

const HOST: &str = "en.wiktionary.org";
const REST_BASE: &str = "https://en.wiktionary.org/api/rest_v1/page/definition/";
const MAX_BODY: u64 = 20 * 1024 * 1024;

/// Wikimedia's User-Agent policy requires a descriptive agent with contact info.
pub const USER_AGENT: &str = concat!(
    "qamus/",
    env!("CARGO_PKG_VERSION"),
    " (https://github.com/korex-f/qamus; English-French dictionary)"
);

/// Characters left unescaped in a title path segment.
const TITLE: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'~');

pub struct WiktionarySource {
    agent: ureq::Agent,
    /// Language keys read from the response, in output order.
    langs: Vec<LangCode>,
}

impl WiktionarySource {
    /// A source that reads only the given language sections of each page.
    pub fn new(langs: Vec<LangCode>) -> Self {
        let agent = ureq::Agent::config_builder()
            .user_agent(USER_AGENT)
            .timeout_connect(Some(Duration::from_secs(5)))
            .timeout_global(Some(Duration::from_secs(15)))
            .http_status_as_error(false)
            .build()
            .into();
        Self { agent, langs }
    }

    /// GET `url`; `Ok(None)` on 404.
    fn get(&self, url: &str) -> Result<Option<String>, SourceError> {
        let mut resp = self
            .agent
            .get(url)
            .header("Accept", "application/json")
            .call()
            .map_err(map_ureq_error)?;
        let status = resp.status().as_u16();
        match status {
            200..=299 => {}
            404 => return Ok(None),
            429 | 503 => {
                let retry_after = resp
                    .headers()
                    .get("retry-after")
                    .and_then(|v| v.to_str().ok())
                    .and_then(|v| v.trim().parse::<u64>().ok())
                    .map(Duration::from_secs);
                if status == 429 || retry_after.is_some() {
                    return Err(SourceError::RateLimited {
                        host: HOST.into(),
                        retry_after,
                    });
                }
                return Err(SourceError::Http {
                    host: HOST.into(),
                    status,
                });
            }
            _ => {
                return Err(SourceError::Http {
                    host: HOST.into(),
                    status,
                });
            }
        }
        resp.body_mut()
            .with_config()
            .limit(MAX_BODY)
            .read_to_string()
            .map(Some)
            .map_err(map_ureq_error)
    }
}

impl Source for WiktionarySource {
    fn id(&self) -> &'static str {
        "wiktionary"
    }

    /// `wiktionary:en,fr`: the language set is part of the key, so a row
    /// cached for `-l en` never masks the French entries of the same page.
    fn cache_key(&self) -> String {
        let mut codes: Vec<&str> = self.langs.iter().map(LangCode::as_str).collect();
        codes.sort_unstable();
        codes.dedup();
        format!("{}:{}", self.id(), codes.join(","))
    }

    fn kind(&self) -> SourceKind {
        SourceKind::Online
    }

    fn lookup(&self, title: &str) -> Result<Option<Vec<Entry>>, SourceError> {
        let Some(body) = self.get(&format!("{REST_BASE}{}", encode_title(title)))? else {
            return Ok(None);
        };
        parse_definitions(title, &body, &self.langs)
            .map(Some)
            .map_err(|e| parse_error(e.to_string()))
    }
}

/// Wiktionary titles use `_` for spaces; everything else is percent-encoded.
pub fn encode_title(title: &str) -> String {
    let title = title.trim().replace(' ', "_");
    utf8_percent_encode(&title, TITLE).to_string()
}

#[derive(Deserialize)]
struct RawEntry {
    #[serde(rename = "partOfSpeech")]
    part_of_speech: String,
    #[serde(default)]
    definitions: Vec<RawDefinition>,
}

#[derive(Deserialize)]
struct RawDefinition {
    #[serde(default)]
    definition: String,
    #[serde(default)]
    examples: Vec<String>,
    #[serde(rename = "parsedExamples", default)]
    parsed_examples: Vec<RawExample>,
}

#[derive(Deserialize)]
struct RawExample {
    example: String,
    translation: Option<String>,
}

/// Parse a REST definition response into entries for the given languages
/// (keys absent from the response are skipped; output follows `langs` order).
pub fn parse_definitions(
    title: &str,
    json: &str,
    langs: &[LangCode],
) -> Result<Vec<Entry>, serde_json::Error> {
    let mut by_lang: HashMap<String, serde_json::Value> = serde_json::from_str(json)?;
    let mut entries = Vec::new();
    for lang in langs {
        let Some(value) = by_lang.remove(lang.as_str()) else {
            continue;
        };
        let raw: Vec<RawEntry> = serde_json::from_value(value)?;
        for r in raw {
            // Nested children in this API start with a usage label; a
            // definition without one begins a new group, so a stray example
            // in a parent's pool can't pull the next top-level sense in.
            let mut groups: Vec<Vec<Sense>> = Vec::new();
            for d in &r.definitions {
                let Some(sense) = convert_definition(d) else {
                    continue;
                };
                let labelled = d
                    .definition
                    .trim_start()
                    .starts_with("<span class=\"usage-label");
                match groups.last_mut() {
                    Some(group) if labelled => group.push(sense),
                    _ => groups.push(vec![sense]),
                }
            }
            let senses: Vec<Sense> = groups.into_iter().flat_map(nest_flattened).collect();
            if senses.is_empty() {
                continue;
            }
            entries.push(Entry {
                word: title.to_owned(),
                lang: lang.clone(),
                pos: normalize_pos(&r.part_of_speech),
                pos_label: r.part_of_speech.trim().to_owned(),
                senses,
            });
        }
    }
    Ok(entries)
}

/// The REST API flattens sense trees. A parent definition embeds its first
/// child in an `<ol>` and carries the union of all its children's examples;
/// the children then follow as ordinary top-level definitions. Rebuild the
/// tree:
///
/// * a definition is a flattened parent when its first listed sub-sense
///   matches (by prefix) the definition right after it;
/// * following definitions are its children while they have no list of their
///   own and all their examples come from the parent's example pool;
/// * examples claimed by children are removed from the parent.
///
/// Anything that doesn't fit the pattern is left unchanged.
fn nest_flattened(senses: Vec<Sense>) -> Vec<Sense> {
    let mut out = Vec::with_capacity(senses.len());
    let mut iter = senses.into_iter().peekable();
    while let Some(mut parent) = iter.next() {
        let is_flattened = match (parent.subsenses.first(), iter.peek()) {
            (Some(listed), Some(next)) => {
                !next.gloss.is_empty() && listed.gloss.starts_with(&next.gloss)
            }
            _ => false,
        };
        if !is_flattened {
            out.push(parent);
            continue;
        }
        let listed = std::mem::take(&mut parent.subsenses);
        let mut pool: Vec<String> = parent.examples.iter().map(|e| e.text.clone()).collect();
        let mut children: Vec<Sense> = Vec::new();
        while let Some(next) = iter.peek() {
            let is_first = children.is_empty();
            let fits =
                next.subsenses.is_empty() && next.examples.iter().all(|e| pool.contains(&e.text));
            if !is_first && !fits {
                break;
            }
            let child = iter.next().expect("peeked");
            for e in &child.examples {
                if let Some(i) = pool.iter().position(|p| *p == e.text) {
                    pool.remove(i);
                }
            }
            children.push(child);
        }
        // Listed sub-senses that never showed up as definitions are kept as text.
        for item in listed {
            if !children.iter().any(|c| item.gloss.starts_with(&c.gloss)) {
                children.push(item);
            }
        }
        parent.examples.retain(|e| pool.contains(&e.text));
        parent.subsenses = children;
        out.push(parent);
    }
    out
}

fn convert_definition(d: &RawDefinition) -> Option<Sense> {
    let cleaned = html::clean_definition(&d.definition);
    if cleaned.text.is_empty() && cleaned.subsenses.is_empty() {
        return None;
    }
    let examples: Vec<Example> = if d.parsed_examples.is_empty() {
        d.examples
            .iter()
            .map(|e| Example {
                text: html::to_text(e),
                translation: None,
            })
            .collect()
    } else {
        d.parsed_examples
            .iter()
            .map(|e| Example {
                text: html::to_text(&e.example),
                translation: e
                    .translation
                    .as_deref()
                    .map(html::to_text)
                    .filter(|t| !t.is_empty()),
            })
            .collect()
    };
    Some(Sense {
        gloss: cleaned.text,
        tags: Vec::new(),
        examples: examples
            .into_iter()
            .filter(|e| !e.text.is_empty())
            .collect(),
        subsenses: cleaned
            .subsenses
            .into_iter()
            .map(|gloss| Sense {
                gloss,
                ..Sense::default()
            })
            .collect(),
    })
}

fn parse_error(reason: String) -> SourceError {
    SourceError::Parse {
        host: HOST.into(),
        reason,
    }
}

fn map_ureq_error(e: ureq::Error) -> SourceError {
    let offline = |reason: String| SourceError::Offline {
        host: HOST.into(),
        reason,
    };
    match e {
        ureq::Error::Timeout(t) => offline(format!("timed out ({t})")),
        ureq::Error::HostNotFound => offline("host not found (are you offline?)".into()),
        ureq::Error::ConnectionFailed => offline("connection failed".into()),
        ureq::Error::Io(io) => offline(io.to_string()),
        ureq::Error::StatusCode(status) => SourceError::Http {
            host: HOST.into(),
            status,
        },
        other => offline(other.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sense(gloss: &str, examples: &[&str], subsenses: &[&str]) -> Sense {
        Sense {
            gloss: gloss.into(),
            tags: vec![],
            examples: examples
                .iter()
                .map(|t| Example {
                    text: (*t).into(),
                    translation: None,
                })
                .collect(),
            subsenses: subsenses
                .iter()
                .map(|g| Sense {
                    gloss: (*g).into(),
                    ..Sense::default()
                })
                .collect(),
        }
    }

    #[test]
    fn nests_flattened_children() {
        let flat = vec![
            // Parent embeds only its first child but aggregates every child's examples.
            sense(
                "To move swiftly.",
                &["a", "b1", "b2", "own"],
                &["To run on feet."],
            ),
            sense("To run on feet.", &["a"], &[]),
            sense("To go fast.", &["b1", "b2"], &[]),
            sense("To juggle.", &[], &[]),
            sense("To flow.", &["f"], &["Of liquid, to flow."]),
            sense("Of liquid, to flow.", &["f"], &[]),
            sense("To fuse.", &["z"], &[]),
        ];
        let tree = nest_flattened(flat);
        let top: Vec<&str> = tree.iter().map(|s| s.gloss.as_str()).collect();
        assert_eq!(top, ["To move swiftly.", "To flow.", "To fuse."]);
        let subs: Vec<&str> = tree[0].subsenses.iter().map(|s| s.gloss.as_str()).collect();
        assert_eq!(subs, ["To run on feet.", "To go fast.", "To juggle."]);
        // Only the example no child claimed stays on the parent.
        let own: Vec<&str> = tree[0].examples.iter().map(|e| e.text.as_str()).collect();
        assert_eq!(own, ["own"]);
        assert_eq!(tree[1].subsenses.len(), 1);
        assert!(tree[1].examples.is_empty());
    }

    #[test]
    fn non_flattened_lists_are_left_alone() {
        let tree = nest_flattened(vec![
            sense("P", &["e"], &["x", "y"]),
            sense("other", &[], &[]),
        ]);
        assert_eq!(tree.len(), 2);
        let subs: Vec<&str> = tree[0].subsenses.iter().map(|s| s.gloss.as_str()).collect();
        assert_eq!(subs, ["x", "y"]);
        assert_eq!(tree[0].examples.len(), 1);
    }

    #[test]
    fn encodes_titles() {
        assert_eq!(encode_title("ice cream"), "ice_cream");
        assert_eq!(encode_title("élève"), "%C3%A9l%C3%A8ve");
        assert_eq!(encode_title("AC/DC"), "AC%2FDC");
    }

    #[test]
    fn cache_key_includes_sorted_languages() {
        let langs = |cs: &[&str]| cs.iter().map(|c| c.parse().unwrap()).collect();
        let a = WiktionarySource::new(langs(&["fr", "en"]));
        let b = WiktionarySource::new(langs(&["en", "fr", "en"]));
        assert_eq!(a.cache_key(), "wiktionary:en,fr");
        assert_eq!(a.cache_key(), b.cache_key());
        assert_ne!(
            a.cache_key(),
            WiktionarySource::new(langs(&["en"])).cache_key()
        );
    }

    #[test]
    fn user_agent_has_contact() {
        assert!(USER_AGENT.starts_with("qamus/"));
        assert!(USER_AGENT.contains("https://github.com/korex-f/qamus"));
    }
}
