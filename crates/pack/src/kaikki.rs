//! Lean serde models of the Kaikki (wiktextract) fields the importer reads.
//! Unknown fields (etymology, categories, descendants, ...) are
//! skipped by serde and never materialized. `null` counts as absent.

use serde::{Deserialize, Deserializer};

fn nd<'de, D, T>(d: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de> + Default,
{
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

/// Etymology numbers are integers in most dumps and strings ("1") in some.
fn int_or_string<'de, D: Deserializer<'de>>(d: D) -> Result<Option<i64>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum V {
        N(i64),
        S(String),
        Other(serde::de::IgnoredAny),
    }
    Ok(match Option::<V>::deserialize(d)? {
        Some(V::N(n)) => Some(n),
        Some(V::S(s)) => s.trim().parse().ok(),
        _ => None,
    })
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Entry {
    #[serde(deserialize_with = "nd")]
    pub word: String,
    #[serde(deserialize_with = "nd")]
    pub pos: String,
    #[serde(deserialize_with = "nd")]
    pub lang_code: String,
    #[serde(deserialize_with = "int_or_string")]
    pub etymology_number: Option<i64>,
    #[serde(deserialize_with = "nd")]
    pub head_templates: Vec<HeadTemplate>,
    #[serde(deserialize_with = "nd")]
    pub forms: Vec<Form>,
    #[serde(deserialize_with = "nd")]
    pub sounds: Vec<Sound>,
    #[serde(deserialize_with = "nd")]
    pub senses: Vec<Sense>,
    #[serde(deserialize_with = "nd")]
    pub translations: Vec<Translation>,
    #[serde(deserialize_with = "nd")]
    pub synonyms: Vec<Synonym>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct HeadTemplate {
    pub expansion: Option<String>,
}

#[derive(Debug, Default, Clone, Deserialize)]
#[serde(default)]
pub struct Form {
    #[serde(deserialize_with = "nd")]
    pub form: String,
    #[serde(deserialize_with = "nd")]
    pub tags: Vec<String>,
    pub source: Option<String>,
}

#[derive(Debug, Default, Clone, Deserialize)]
#[serde(default)]
pub struct Sound {
    pub ipa: Option<String>,
    /// Commons file name of a recording (separate objects from the IPA ones).
    pub audio: Option<String>,
    pub ogg_url: Option<String>,
    pub mp3_url: Option<String>,
    #[serde(deserialize_with = "nd")]
    pub tags: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Sense {
    #[serde(deserialize_with = "nd")]
    pub glosses: Vec<String>,
    #[serde(deserialize_with = "nd")]
    pub tags: Vec<String>,
    #[serde(deserialize_with = "nd")]
    pub raw_tags: Vec<String>,
    #[serde(deserialize_with = "nd")]
    pub topics: Vec<String>,
    pub qualifier: Option<String>,
    pub id: Option<String>,
    #[serde(deserialize_with = "nd")]
    pub examples: Vec<Example>,
    #[serde(deserialize_with = "nd")]
    pub synonyms: Vec<Synonym>,
    #[serde(deserialize_with = "nd")]
    pub translations: Vec<Translation>,
    #[serde(deserialize_with = "nd")]
    pub form_of: Vec<WordRef>,
    #[serde(deserialize_with = "nd")]
    pub alt_of: Vec<WordRef>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct WordRef {
    pub word: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Example {
    #[serde(deserialize_with = "nd")]
    pub text: String,
    #[serde(rename = "type")]
    pub kind: Option<String>,
    pub english: Option<String>,
    pub translation: Option<String>,
    /// Bibliographic reference; only quotations carry one.
    #[serde(rename = "ref")]
    pub reference: Option<serde_json::Value>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Synonym {
    pub word: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Translation {
    pub lang_code: Option<String>,
    pub code: Option<String>,
    pub word: Option<String>,
    pub sense: Option<String>,
    #[serde(deserialize_with = "nd")]
    pub tags: Vec<String>,
    pub note: Option<String>,
    #[serde(rename = "_dis1")]
    pub dis1: Option<String>,
}

impl Translation {
    pub fn is_lang(&self, code: &str) -> bool {
        self.lang_code.as_deref() == Some(code) || self.code.as_deref() == Some(code)
    }
}

impl Sense {
    /// Form-of / alt-of senses (inflections and alternative spellings).
    pub fn is_form_of(&self) -> bool {
        !self.form_of.is_empty()
            || !self.alt_of.is_empty()
            || self.tags.iter().any(|t| t == "form-of" || t == "alt-of")
    }

    /// The sense's own text: the last gloss.
    pub fn gloss(&self) -> Option<&str> {
        self.glosses
            .last()
            .map(|g| g.trim())
            .filter(|g| !g.is_empty())
    }
}

impl Example {
    /// A quotation: typed so, carrying a `ref`, an elided excerpt (text
    /// starting with "[…]" or "[...]"), or an untyped citation block.
    pub fn is_quotation(&self) -> bool {
        let t = self.text.trim_start();
        self.kind.as_deref() == Some("quotation")
            || self.reference.is_some()
            || t.starts_with("[…]")
            || t.starts_with("[...]")
            // Untyped "1782 Author Title\n“quote”": a citation line, then the quote.
            || (self.kind.as_deref() != Some("example") && t.contains('\n'))
    }

    /// `english` or `translation` (equal in samples; the big-file French
    /// lines may carry only `translation`).
    pub fn translated(&self) -> Option<&str> {
        self.english
            .as_deref()
            .or(self.translation.as_deref())
            .map(str::trim)
            .filter(|t| !t.is_empty())
    }
}

impl Entry {
    /// Every sense is a form-of/alt-of (and there is at least one).
    pub fn is_form_of_stub(&self) -> bool {
        !self.senses.is_empty() && self.senses.iter().all(Sense::is_form_of)
    }

    /// Head expansion of the first head template.
    pub fn head(&self) -> Option<&str> {
        self.head_templates
            .first()
            .and_then(|h| h.expansion.as_deref())
            .map(str::trim)
            .filter(|h| !h.is_empty())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn quotations_are_recognised() {
        let ex = |j: &str| serde_json::from_str::<Example>(j).unwrap();
        assert!(ex(r#"{"text":"x","type":"quotation"}"#).is_quotation());
        assert!(ex(r#"{"text":"x","ref":"Book, 1900"}"#).is_quotation());
        assert!(ex(r#"{"text":"[…] and on the 18th","type":"example"}"#).is_quotation());
        assert!(ex(r#"{"text":"[...] and"}"#).is_quotation());
        assert!(ex(r#"{"text":"1782 Burney\n“luck”"}"#).is_quotation());
        assert!(!ex(r#"{"text":"I ran home.","type":"example"}"#).is_quotation());
        assert!(!ex(r#"{"text":"Il court."}"#).is_quotation());
    }

    use super::*;

    #[test]
    fn parses_lean_entries() {
        let e: Entry = serde_json::from_str(
            r#"{"word":"w","pos":"noun","lang_code":"en","etymology_number":"2","unknown":{"a":[1]},
                "forms":null,
                "senses":[{"glosses":["g"],"tags":["form-of"],"form_of":[{"word":"x"}],"examples":[{"text":"t","english":"e"}]}]}"#,
        )
        .unwrap();
        assert_eq!(e.etymology_number, Some(2));
        assert!(e.forms.is_empty());
        assert!(e.is_form_of_stub());
        assert_eq!(e.senses[0].examples[0].translated(), Some("e"));
        let e: Entry =
            serde_json::from_str(r#"{"etymology_number":3,"senses":[{"glosses":["g"]}]}"#).unwrap();
        assert_eq!(e.etymology_number, Some(3));
        assert!(!e.is_form_of_stub());
    }

    #[test]
    fn translation_language_matches_either_field() {
        let t: Translation = serde_json::from_str(r#"{"code":"fr","word":"a"}"#).unwrap();
        assert!(t.is_lang("fr") && !t.is_lang("de"));
    }
}
