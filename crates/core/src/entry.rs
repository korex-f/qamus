//! Structured results assembled from a pack: the `--json` contract v2.
//!
//! Front-ends only render these types; every lookup and assembly decision
//! lives in [`crate::pack`]. Optional fields and empty lists are omitted when
//! serializing. `origin` and `matched` are always present so consumers can
//! mark heuristic data.
//!
//! Every result carries `schema` = [`crate::JSON_SCHEMA_VERSION`] (2). The REST
//! [`crate::LookupResult`] is internal; REST data reaches front-ends as a
//! [`DefinitionEntry`] / [`Overview`] built by [`crate::Dictionary`].

use serde::{Deserialize, Serialize};

use crate::model::{LangCode, MatchKind, Provenance};

fn is_empty_vec<T>(v: &[T]) -> bool {
    v.is_empty()
}

/// One transcription. `accents` are normalized to `BrE` / `AmE`, else raw.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pronunciation {
    pub ipa: String,
    #[serde(default, skip_serializing_if = "is_empty_vec")]
    pub accents: Vec<String>,
}

/// Where recordings are served from; the pack stores paths relative to it.
pub const AUDIO_BASE: &str = "https://upload.wikimedia.org/wikipedia/commons/";

const FILE_NAME: &percent_encoding::AsciiSet = &percent_encoding::NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'~');

/// One pronunciation recording on Wikimedia Commons. Each file has its own
/// licence, shown on its Commons page (`credit_url`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Audio {
    /// Commons file name, for credit.
    pub file: String,
    #[serde(skip_serializing_if = "is_empty_vec")]
    pub accents: Vec<String>,
    pub ogg_url: String,
    pub mp3_url: String,
    pub credit_url: String,
}

impl Audio {
    /// Build from the pack's relative paths. `None` when a path is not a plain
    /// relative path (empty, absolute, containing `..`, `?`, `#`, a
    /// backslash, whitespace or control characters).
    pub fn new(file: String, ogg: &str, mp3: &str, accents: Vec<String>) -> Option<Audio> {
        let ok = |p: &str| {
            !p.is_empty()
                && p.len() <= 300
                && !p.starts_with('/')
                && !p.contains("..")
                && !p.contains(['?', '#', '\\'])
                && !p.chars().any(|c| c.is_control() || c.is_whitespace())
        };
        if !ok(ogg) || !ok(mp3) || file.is_empty() {
            return None;
        }
        let name = file.replace(' ', "_");
        let credit_url = format!(
            "https://commons.wikimedia.org/wiki/File:{}",
            percent_encoding::utf8_percent_encode(&name, FILE_NAME)
        );
        Some(Audio {
            file,
            accents,
            ogg_url: format!("{AUDIO_BASE}{ogg}"),
            mp3_url: format!("{AUDIO_BASE}{mp3}"),
            credit_url,
        })
    }
}

/// An inflected form, e.g. `ran` with tags `["past"]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Form {
    pub form: String,
    #[serde(default, skip_serializing_if = "is_empty_vec")]
    pub tags: Vec<String>,
}

/// One target-language equivalent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TranslationItem {
    pub word: String,
    /// `m`, `f`, `pl`, `m/f`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gender: Option<String>,
    #[serde(skip_serializing_if = "is_empty_vec")]
    pub labels: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// Where a translation group came from (see AGENTS.md, "Pack schema").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    /// An English entry's translation table.
    Table,
    /// Derived from a French entry whose English gloss equals the headword.
    ReverseGloss,
    /// FR->EN: the French entry's own English glosses.
    Gloss,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExampleSource {
    Wiktionary,
    Tatoeba,
}

/// How an example was attached.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Matched {
    Sense,
    Translation,
    /// Only matched on the headword: the "more examples" pool.
    Headword,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ExamplePair {
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub translation: Option<String>,
    pub source: ExampleSource,
    pub matched: Matched,
    /// Tatoeba author (CC BY 2.0 FR needs per-author credit).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tatoeba_id: Option<i64>,
    /// Author of the translation sentence (Tatoeba pairs only).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub translation_author: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tatoeba_translation_id: Option<i64>,
}

/// One numbered sense of a bilingual entry: a translation group.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BilingualSense {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub indicator: Option<String>,
    #[serde(skip_serializing_if = "is_empty_vec")]
    pub labels: Vec<String>,
    #[serde(skip_serializing_if = "is_empty_vec")]
    pub domains: Vec<String>,
    /// Heuristic subject/object markers; experimental.
    #[serde(skip_serializing_if = "is_empty_vec")]
    pub collocates: Vec<String>,
    pub translations: Vec<TranslationItem>,
    #[serde(skip_serializing_if = "is_empty_vec")]
    pub examples: Vec<ExamplePair>,
    pub origin: Origin,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BilingualSection {
    pub pos: String,
    pub pos_label: String,
    #[serde(skip_serializing_if = "is_empty_vec")]
    pub forms: Vec<Form>,
    pub senses: Vec<BilingualSense>,
}

/// Provenance of the pack that answered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PackInfo {
    pub name: String,
    pub version: String,
    pub attribution: String,
}

/// Oxford-Hachette-style entry, either direction.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BilingualEntry {
    pub schema: u32,
    pub query: String,
    pub headword: String,
    pub source_lang: LangCode,
    pub target_lang: LangCode,
    #[serde(rename = "match")]
    pub match_kind: MatchKind,
    #[serde(skip_serializing_if = "is_empty_vec")]
    pub pronunciations: Vec<Pronunciation>,
    /// Recordings (Wikimedia Commons), when the pack has any.
    #[serde(skip_serializing_if = "is_empty_vec")]
    pub audio: Vec<Audio>,
    pub sections: Vec<BilingualSection>,
    #[serde(skip_serializing_if = "is_empty_vec")]
    pub more_examples: Vec<ExamplePair>,
    pub pack: PackInfo,
}

/// A monolingual sense; `subsenses` nest through `parent_id`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DefinitionSense {
    pub gloss: String,
    #[serde(skip_serializing_if = "is_empty_vec")]
    pub labels: Vec<String>,
    #[serde(skip_serializing_if = "is_empty_vec")]
    pub domains: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub qualifier: Option<String>,
    #[serde(skip_serializing_if = "is_empty_vec")]
    pub examples: Vec<ExamplePair>,
    #[serde(skip_serializing_if = "is_empty_vec")]
    pub subsenses: Vec<DefinitionSense>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DefinitionSection {
    pub pos: String,
    pub pos_label: String,
    #[serde(skip_serializing_if = "is_empty_vec")]
    pub forms: Vec<Form>,
    pub senses: Vec<DefinitionSense>,
    #[serde(skip_serializing_if = "is_empty_vec")]
    pub synonyms: Vec<String>,
}

/// Monolingual entry for `--def`, from a pack or the REST fallback.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DefinitionEntry {
    pub schema: u32,
    pub query: String,
    pub headword: String,
    pub lang: LangCode,
    #[serde(rename = "match")]
    pub match_kind: MatchKind,
    #[serde(skip_serializing_if = "is_empty_vec")]
    pub pronunciations: Vec<Pronunciation>,
    /// Recordings (pack entries only).
    #[serde(skip_serializing_if = "is_empty_vec")]
    pub audio: Vec<Audio>,
    pub sections: Vec<DefinitionSection>,
    /// `pack` or `wiktionary` (the REST fallback).
    pub source: String,
    /// Present for packs only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pack: Option<PackInfo>,
    /// Present for the REST fallback only (cached / stale / fetched_at).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provenance: Option<Provenance>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CardSense {
    pub pos_label: String,
    pub gloss: String,
    #[serde(skip_serializing_if = "is_empty_vec")]
    pub labels: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CardTranslation {
    pub pos_label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub indicator: Option<String>,
    pub translations: Vec<TranslationItem>,
}

/// One card of the Spotlight-like overview.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Card {
    Definition {
        lang: LangCode,
        headword: String,
        #[serde(skip_serializing_if = "is_empty_vec")]
        pronunciations: Vec<Pronunciation>,
        #[serde(skip_serializing_if = "is_empty_vec")]
        audio: Vec<Audio>,
        senses: Vec<CardSense>,
    },
    Synonyms {
        lang: LangCode,
        words: Vec<String>,
    },
    Translation {
        source_lang: LangCode,
        target_lang: LangCode,
        senses: Vec<CardTranslation>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Overview {
    pub schema: u32,
    pub query: String,
    pub cards: Vec<Card>,
    /// Hints for fuller views, e.g. `--fr`, `--def`.
    #[serde(skip_serializing_if = "is_empty_vec")]
    pub more: Vec<String>,
    /// A message for the user, e.g. that no offline data is installed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notice: Option<String>,
}

/// How a [`Suggestion`] matched the typed prefix.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SuggestMatch {
    /// The normalized prefix is the headword.
    Exact,
    /// The prefix is an inflected form of this lemma ("ran" gives run).
    Inflection,
    /// The headword starts with the prefix.
    Prefix,
    /// A close spelling of the prefix (Damerau-Levenshtein, "huose" gives
    /// house); only when nothing else matched.
    Fuzzy,
}

/// One completion candidate from [`crate::Dictionary::suggest`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Suggestion {
    pub word: String,
    pub lang: LangCode,
    pub matched: SuggestMatch,
}
