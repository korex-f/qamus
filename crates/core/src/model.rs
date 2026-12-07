//! Data model shared by every source, the cache and all front-ends.
//!
//! The `Serialize` impls here *are* the `--json` contract (see CLAUDE.md):
//! renaming or removing a field requires bumping [`JSON_SCHEMA_VERSION`].

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// Version of the JSON output contract. Bump on any breaking change.
pub const JSON_SCHEMA_VERSION: u32 = 1;

/// Languages qamus understands. Codes are Wiktionary's (ISO 639-1 here).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lang {
    En,
    Fr,
    Ar,
}

impl Lang {
    /// Every supported language, in display order.
    pub const ALL: [Lang; 3] = [Lang::En, Lang::Fr, Lang::Ar];

    pub fn code(self) -> &'static str {
        match self {
            Lang::En => "en",
            Lang::Fr => "fr",
            Lang::Ar => "ar",
        }
    }

    pub fn from_code(code: &str) -> Option<Lang> {
        match code.trim().to_ascii_lowercase().as_str() {
            "en" | "eng" | "english" => Some(Lang::En),
            "fr" | "fra" | "fre" | "french" => Some(Lang::Fr),
            "ar" | "ara" | "arabic" => Some(Lang::Ar),
            _ => None,
        }
    }

    /// English name of the language.
    pub fn name(self) -> &'static str {
        match self {
            Lang::En => "English",
            Lang::Fr => "French",
            Lang::Ar => "Arabic",
        }
    }

    /// The language's name for itself.
    pub fn native_name(self) -> &'static str {
        match self {
            Lang::En => "English",
            Lang::Fr => "Français",
            Lang::Ar => "العربية",
        }
    }

    pub fn is_rtl(self) -> bool {
        matches!(self, Lang::Ar)
    }
}

impl fmt::Display for Lang {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("unsupported language '{0}' (supported: en, fr, ar)")]
pub struct UnknownLang(pub String);

impl FromStr for Lang {
    type Err = UnknownLang;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Lang::from_code(s).ok_or_else(|| UnknownLang(s.to_owned()))
    }
}

/// One headword in one language with one part of speech.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    /// Page title the entry came from (not serialized per entry: the result carries it).
    #[serde(skip_serializing)]
    pub word: String,
    #[serde(skip_serializing)]
    pub lang: Lang,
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

/// Translations of one sense of an English word.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TranslationGroup {
    pub pos: String,
    pub pos_label: String,
    /// Short gloss identifying the sense ("to move quickly on two feet").
    pub sense: Option<String>,
    pub translations: Vec<Translation>,
    /// English words whose translation tables cover this sense instead.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub see: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Translation {
    pub lang: Lang,
    pub word: String,
    /// Display form if it differs from the lemma (e.g. `s'écouler` for `écouler`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub alt: Option<String>,
    /// Romanization (Arabic transliteration).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub roman: Option<String>,
    /// Grammatical gender/number codes: `m`, `f`, `m-p`, …
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gender: Option<String>,
}

/// How the query was turned into the title that matched.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MatchKind {
    /// The query as typed.
    Exact,
    /// Arabic tashkeel/tatweel removed.
    DiacriticsStripped,
    /// Lowercased (Wiktionary titles are case-sensitive).
    Lowercased,
    /// Arabic alef/ya/ta-marbuta folding (opt-in).
    Folded,
}

/// Provenance shared by lookup and translate results.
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
    pub code: Lang,
    pub name: &'static str,
    pub entries: Vec<Entry>,
}

/// Result of `qamus lookup`. This is the JSON contract.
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
    /// Present only when translations were requested (`lookup -t`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub translations: Option<TranslateResult>,
}

/// Result of `qamus translate`. Also embedded in [`LookupResult`].
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TranslateResult {
    pub schema: u32,
    pub found: bool,
    pub query: String,
    pub resolved: String,
    #[serde(rename = "match")]
    pub match_kind: MatchKind,
    #[serde(flatten)]
    pub provenance: Provenance,
    pub targets: Vec<Lang>,
    pub groups: Vec<TranslationGroup>,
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
    fn lang_parsing() {
        assert_eq!("FR".parse::<Lang>().unwrap(), Lang::Fr);
        assert_eq!(" ar ".parse::<Lang>().unwrap(), Lang::Ar);
        assert!("es".parse::<Lang>().is_err());
    }

    #[test]
    fn pos_normalization() {
        assert_eq!(normalize_pos("Proper noun"), "proper_noun");
        assert_eq!(normalize_pos("Verb"), "verb");
    }

    #[test]
    fn lang_serializes_as_code() {
        assert_eq!(serde_json::to_string(&Lang::Ar).unwrap(), "\"ar\"");
    }
}
