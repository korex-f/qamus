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

/// Longest word (in chars) [`bounded_distance`] compares.
pub const MAX_DISTANCE_LEN: usize = 40;

/// Damerau-Levenshtein distance (optimal string alignment: insert, delete,
/// substitute, swap two adjacent characters) between `a` and `b`, compared on
/// chars. `None` when it exceeds `max`; the length difference alone rules most
/// pairs out, and a row whose minimum is above `max` stops the scan. Words of
/// more than [`MAX_DISTANCE_LEN`] chars are never within distance.
pub fn bounded_distance(a: &[char], b: &[char], max: usize) -> Option<usize> {
    if a.len().abs_diff(b.len()) > max || a.len() > MAX_DISTANCE_LEN || b.len() > MAX_DISTANCE_LEN {
        return None;
    }
    // Fixed rows on the stack: this runs once per candidate headword.
    let mut prev2 = [0usize; MAX_DISTANCE_LEN + 1];
    let mut prev = [0usize; MAX_DISTANCE_LEN + 1];
    let mut cur = [0usize; MAX_DISTANCE_LEN + 1];
    for (j, p) in prev.iter_mut().enumerate().take(b.len() + 1) {
        *p = j;
    }
    for i in 1..=a.len() {
        cur[0] = i;
        let mut row_min = cur[0];
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            let mut d = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                d = d.min(prev2[j - 2] + 1);
            }
            cur[j] = d;
            row_min = row_min.min(d);
        }
        if row_min > max {
            return None;
        }
        std::mem::swap(&mut prev2, &mut prev);
        std::mem::swap(&mut prev, &mut cur);
    }
    let d = prev[b.len()];
    (d <= max).then_some(d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_distance_is_osa_on_chars() {
        let d = |a: &str, b: &str, m| {
            bounded_distance(
                &a.chars().collect::<Vec<_>>(),
                &b.chars().collect::<Vec<_>>(),
                m,
            )
        };
        assert_eq!(d("house", "house", 2), Some(0));
        assert_eq!(d("huose", "house", 1), Some(1)); // transposition
        assert_eq!(d("hous", "house", 1), Some(1));
        assert_eq!(d("maisn", "maison", 1), Some(1));
        assert_eq!(d("hse", "house", 2), Some(2));
        assert_eq!(d("hse", "house", 1), None);
        assert_eq!(d("ca", "abc", 2), Some(3).filter(|&x| x <= 2)); // OSA: 3
        assert_eq!(d("élève", "eleve", 1), Some(2).filter(|&x| x <= 1));
        assert_eq!(d("", "ab", 2), Some(2));
        assert_eq!(d("abcdef", "ab", 2), None);
    }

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
