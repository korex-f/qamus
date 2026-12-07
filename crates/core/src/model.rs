//! Data model shared by every source, the cache and all front-ends.
//!
//! The `Serialize` impls here *are* the `--json` contract (see CLAUDE.md):
//! renaming or removing a field requires bumping [`JSON_SCHEMA_VERSION`].

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// Version of the JSON output contract (the `schema` field of every result).
/// Bump on any breaking change. Schema 2 is the pack-derived structures in
/// [`crate::entry`]; the REST [`LookupResult`] is internal (it feeds the
/// definition fallback) and is no longer printed by the CLI.
pub const JSON_SCHEMA_VERSION: u32 = 2;

/// Languages looked up when the caller does not choose: English and French.
/// A named default, not a limit: any valid [`LangCode`] is accepted.
pub const DEFAULT_LANGS: [&str; 2] = ["en", "fr"];

/// [`DEFAULT_LANGS`] as codes.
pub fn default_langs() -> Vec<LangCode> {
    DEFAULT_LANGS
        .iter()
        .map(|c| c.parse().expect("DEFAULT_LANGS are valid codes"))
        .collect()
}

/// A validated, BCP-47-like language code: 2-3 lowercase ASCII letters,
/// optionally followed by `-` and a 1-8 character lowercase alphanumeric
/// subtag (`en`, `fr`, `ara`, `zh-hant`). Serializes as a plain string.
///
/// Parsing is forgiving about surrounding whitespace and case (`" FR "` is
/// `fr`); the stored value is always canonical.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LangCode(String);

impl LangCode {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("invalid language code '{0}' (expected e.g. 'en', 'fr', 'ara' or 'zh-hant')")]
pub struct InvalidLangCode(pub String);

impl FromStr for LangCode {
    type Err = InvalidLangCode;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let code = s.trim().to_ascii_lowercase();
        let (primary, subtag) = match code.split_once('-') {
            Some((p, t)) => (p, Some(t)),
            None => (code.as_str(), None),
        };
        let primary_ok =
            (2..=3).contains(&primary.len()) && primary.bytes().all(|b| b.is_ascii_lowercase());
        let subtag_ok = subtag.is_none_or(|t| {
            (1..=8).contains(&t.len())
                && t.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        });
        if primary_ok && subtag_ok {
            Ok(LangCode(code))
        } else {
            Err(InvalidLangCode(s.to_owned()))
        }
    }
}

impl fmt::Display for LangCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Serialize for LangCode {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for LangCode {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        s.parse().map_err(serde::de::Error::custom)
    }
}

/// Built-in fallback names: `(code, English name, native name)`. Only used
/// when no pack provides a `languages` table (step 2); packs take precedence.
const BUILTIN_LANGS: &[(&str, &str, &str)] =
    &[("en", "English", "English"), ("fr", "French", "Français")];

fn builtin(code: &LangCode) -> Option<&'static (&'static str, &'static str, &'static str)> {
    BUILTIN_LANGS.iter().find(|(c, _, _)| *c == code.as_str())
}

/// Codes of the built-in language table (used before any pack is installed).
pub fn builtin_langs() -> Vec<LangCode> {
    BUILTIN_LANGS
        .iter()
        .map(|(c, _, _)| c.parse().expect("built-in codes are valid"))
        .collect()
}

/// English name of a language, if the built-in table knows it.
pub fn lang_name(code: &LangCode) -> Option<&'static str> {
    builtin(code).map(|(_, name, _)| *name)
}

/// The language's name for itself, if the built-in table knows it.
pub fn native_name(code: &LangCode) -> Option<&'static str> {
    builtin(code).map(|(_, _, native)| *native)
}

/// One headword in one language with one part of speech.
///
/// `word` and `lang` are skipped when serializing: in `--json` output the
/// enclosing result already carries the title and the language section, so
/// repeating them per entry would only add noise. The REST cache therefore
/// uses its own private serialization that keeps them.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Entry {
    /// Page title the entry came from.
    #[serde(skip_serializing)]
    pub word: String,
    #[serde(skip_serializing)]
    pub lang: LangCode,
    /// Normalized part of speech: `noun`, `verb`, `proper_noun`, …
    pub pos: String,
    /// Upstream label, e.g. `Proper noun`.
    pub pos_label: String,
    pub senses: Vec<Sense>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Sense {
    /// Clean text, no markup. May be empty when the sense only groups sub-senses.
    pub gloss: String,
    /// Usage labels such as `transitive`. Empty for the REST source (it drops them).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub examples: Vec<Example>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub subsenses: Vec<Sense>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Example {
    pub text: String,
    /// English translation of a foreign-language example, if upstream has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub translation: Option<String>,
}

/// How the query was turned into the title that matched.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MatchKind {
    /// The query as typed.
    Exact,
    /// Lowercased (Wiktionary titles are case-sensitive).
    Lowercased,
    /// Combining marks removed: `élève` → `eleve`.
    DiacriticsStripped,
    /// An inflected form of the headword: `ran` → `run` (pack `form_index`).
    Inflection,
}

/// Provenance of a lookup result.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Provenance {
    /// Source id, e.g. `wiktionary`.
    pub source: String,
    /// Served from the local cache without a network request.
    pub cached: bool,
    /// Served from an expired cache entry because the source was unreachable.
    pub stale: bool,
    /// Unix seconds when the data was fetched from upstream.
    pub fetched_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LanguageSection {
    pub code: LangCode,
    /// English name from the built-in table, or the code when unknown.
    pub name: String,
    pub entries: Vec<Entry>,
}

/// Result of a REST lookup ([`crate::Dictionary::lookup`]). Internal: the CLI
/// prints [`crate::DefinitionEntry`] / [`crate::Overview`] instead.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LookupResult {
    pub schema: u32,
    pub found: bool,
    /// The query exactly as given.
    pub query: String,
    /// The title that matched.
    pub resolved: String,
    #[serde(rename = "match")]
    pub match_kind: MatchKind,
    #[serde(flatten)]
    pub provenance: Provenance,
    pub languages: Vec<LanguageSection>,
}

/// Normalize an upstream part-of-speech label: `Proper noun` → `proper_noun`.
pub fn normalize_pos(label: &str) -> String {
    label
        .trim()
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join("_")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lang_code_parsing() {
        assert_eq!("FR".parse::<LangCode>().unwrap().as_str(), "fr");
        assert_eq!(" ara ".parse::<LangCode>().unwrap().as_str(), "ara");
        assert_eq!("zh-hant".parse::<LangCode>().unwrap().as_str(), "zh-hant");
        assert_eq!("pt-BR".parse::<LangCode>().unwrap().as_str(), "pt-br");
        for bad in [
            "",
            "e",
            "english",
            "e1",
            "en-",
            "-en",
            "en-hant-x",
            "en_us",
            "é",
            "en-toolongsub",
        ] {
            assert!(bad.parse::<LangCode>().is_err(), "{bad:?}");
        }
    }

    #[test]
    fn lang_code_json_is_a_plain_string() {
        let c: LangCode = "fr".parse().unwrap();
        assert_eq!(serde_json::to_string(&c).unwrap(), "\"fr\"");
        assert_eq!(
            serde_json::from_str::<LangCode>("\"en\"").unwrap().as_str(),
            "en"
        );
        assert!(serde_json::from_str::<LangCode>("\"EN!\"").is_err());
    }

    #[test]
    fn builtin_names_are_a_fallback() {
        let fr: LangCode = "fr".parse().unwrap();
        assert_eq!(lang_name(&fr), Some("French"));
        assert_eq!(native_name(&fr), Some("Français"));
        assert_eq!(lang_name(&"de".parse().unwrap()), None);
        assert_eq!(default_langs().len(), DEFAULT_LANGS.len());
    }

    #[test]
    fn pos_normalization() {
        assert_eq!(normalize_pos("Proper noun"), "proper_noun");
        assert_eq!(normalize_pos("Verb"), "verb");
    }
}
