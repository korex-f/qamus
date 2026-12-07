//! Generic query normalization: whitespace, diacritics, case.
//!
//! Nothing here is language-specific. Per-language rules (for example tatweel
//! in a right-to-left script) belong in per-language configuration, not in this module.

use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

/// Collapse internal whitespace and trim.
pub fn clean_query(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Remove combining marks: NFD, drop `General_Category=Mark` characters
/// (`is_combining_mark`), recompose with NFC. `élève` → `eleve`.
pub fn strip_diacritics(s: &str) -> String {
    s.nfd().filter(|&c| !is_combining_mark(c)).nfc().collect()
}

/// The diacritic- and case-insensitive key stored in `word_norm` columns:
/// [`clean_query`], then [`strip_diacritics`], then lowercase.
pub fn search_key(s: &str) -> String {
    strip_diacritics(&clean_query(s)).to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_diacritics() {
        assert_eq!(strip_diacritics("élève"), "eleve");
        assert_eq!(strip_diacritics("naïve café"), "naive cafe");
        assert_eq!(strip_diacritics("maison"), "maison");
        // Already-decomposed input gives the same result.
        assert_eq!(strip_diacritics("e\u{301}le\u{300}ve"), "eleve");
    }

    #[test]
    fn search_key_is_case_and_diacritic_insensitive() {
        assert_eq!(search_key("élève"), "eleve");
        assert_eq!(search_key("Maison"), "maison");
        assert_eq!(search_key("  Naïve   Café "), "naive cafe");
        assert_eq!(search_key("ice  cream"), "ice cream");
    }

    #[test]
    fn clean_query_collapses_whitespace() {
        assert_eq!(clean_query("  ice \t cream\n"), "ice cream");
    }
}
