//! Query normalization, with Arabic as a first-class case.
//!
//! * [`strip_arabic_marks`] removes tashkeel (U+064B–U+0652), superscript alef
//!   (U+0670) and tatweel (U+0640). This is always applied to cache keys and
//!   tried as a fallback when the exact query misses.
//! * [`fold_arabic`] unifies letter variants that users commonly type
//!   interchangeably. It changes meaning in some words, so it is **opt-in**.

/// Tashkeel (harakat, tanwin, shadda, sukun), superscript alef, tatweel.
pub fn is_arabic_mark(c: char) -> bool {
    matches!(c, '\u{064B}'..='\u{0652}' | '\u{0670}' | '\u{0640}')
}

/// True for code points in the Arabic script blocks.
pub fn is_arabic_char(c: char) -> bool {
    matches!(c,
        '\u{0600}'..='\u{06FF}'   // Arabic
        | '\u{0750}'..='\u{077F}' // Arabic Supplement
        | '\u{0870}'..='\u{08FF}' // Arabic Extended-B/A
        | '\u{FB50}'..='\u{FDFF}' // Presentation Forms-A
        | '\u{FE70}'..='\u{FEFF}' // Presentation Forms-B
    )
}

pub fn contains_arabic(s: &str) -> bool {
    s.chars().any(is_arabic_char)
}

/// Remove tashkeel, superscript alef and tatweel: `كِتَاب` → `كتاب`.
pub fn strip_arabic_marks(s: &str) -> String {
    s.chars().filter(|&c| !is_arabic_mark(c)).collect()
}

/// Fold letter variants: alef forms → `ا`, alef maqsura → `ي`, ta marbuta → `ه`.
pub fn fold_arabic(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'أ' | 'إ' | 'آ' | 'ٱ' => 'ا',
            'ى' => 'ي',
            'ة' => 'ه',
            other => other,
        })
        .collect()
}

/// Collapse internal whitespace and trim.
pub fn clean_query(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Spellings that fold to the same form as `s`, for searching an index that
/// stores canonical spellings (like Wiktionary titles). Covers the usual
/// positions: initial alef (ا → أ/إ/آ), final ha (ه → ة), final ya (ي → ى).
/// Includes `fold_arabic(s)` itself. At most 8 variants.
pub fn fold_variants(s: &str) -> Vec<String> {
    let base = fold_arabic(s);
    let chars: Vec<char> = base.chars().collect();
    let Some((&first, _)) = chars.split_first() else {
        return Vec::new();
    };
    let firsts: &[char] = if first == 'ا' {
        &['ا', 'أ', 'إ', 'آ']
    } else {
        &[first]
    };
    let last = *chars.last().expect("non-empty");
    let lasts: &[char] = match last {
        'ه' if chars.len() > 1 => &['ه', 'ة'],
        'ي' if chars.len() > 1 => &['ي', 'ى'],
        _ => &[last],
    };
    let mut out = Vec::new();
    for &f in firsts {
        for &l in lasts {
            let mut v = chars.clone();
            v[0] = f;
            if v.len() > 1 {
                *v.last_mut().expect("non-empty") = l;
            }
            let v: String = v.into_iter().collect();
            if !out.contains(&v) {
                out.push(v);
            }
        }
    }
    out
}

/// The diacritic- and case-insensitive key stored in `word_norm` columns.
pub fn search_key(s: &str) -> String {
    strip_arabic_marks(&clean_query(s)).to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_tashkeel() {
        assert_eq!(strip_arabic_marks("كِتَاب"), "كتاب");
        // fatha, damma, kasra, sukun, shadda, tanwin
        assert_eq!(strip_arabic_marks("مُدَرِّسٌ"), "مدرس");
        assert_eq!(strip_arabic_marks("كِتَابًا"), "كتابا");
    }

    #[test]
    fn strips_tatweel_and_superscript_alef() {
        assert_eq!(strip_arabic_marks("كتـــاب"), "كتاب");
        assert_eq!(strip_arabic_marks("هٰذا"), "هذا");
    }

    #[test]
    fn latin_untouched() {
        assert_eq!(strip_arabic_marks("maison"), "maison");
        assert_eq!(strip_arabic_marks("élève"), "élève");
    }

    #[test]
    fn folding_is_separate_and_explicit() {
        // Stripping never folds.
        assert_eq!(strip_arabic_marks("أحمد"), "أحمد");
        assert_eq!(fold_arabic("أحمد"), "احمد");
        assert_eq!(fold_arabic("إسلام"), "اسلام");
        assert_eq!(fold_arabic("آية"), "ايه");
        assert_eq!(fold_arabic("مستشفى"), "مستشفي");
        assert_eq!(fold_arabic("مدرسة"), "مدرسه");
    }

    #[test]
    fn fold_variants_cover_common_positions() {
        let v = fold_variants("مدرسه");
        assert!(v.contains(&"مدرسة".to_string()), "{v:?}");
        let v = fold_variants("اسلام");
        assert!(v.contains(&"إسلام".to_string()), "{v:?}");
        let v = fold_variants("مستشفي");
        assert!(v.contains(&"مستشفى".to_string()), "{v:?}");
        assert!(fold_variants("ابي").len() <= 8);
        assert_eq!(fold_variants("maison"), vec!["maison"]);
    }

    #[test]
    fn search_key_is_case_and_diacritic_insensitive() {
        assert_eq!(search_key("  Maison "), "maison");
        assert_eq!(search_key("كِتَاب"), search_key("كتاب"));
        assert_eq!(search_key("ice  cream"), "ice cream");
    }

    #[test]
    fn detects_arabic() {
        assert!(contains_arabic("plural of كاتب"));
        assert!(!contains_arabic("maison"));
    }
}
