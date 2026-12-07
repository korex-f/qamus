//! RTL-safe text for plain-text front-ends (CLI, TUI).
//!
//! Wraps each run of Arabic text in Unicode directional isolates
//! (FSI U+2068 … PDI U+2069). In bidi-aware terminals this stops Arabic runs
//! from reordering the neutral characters around them (parentheses, commas,
//! numbers) in a mixed Latin/Arabic line. GUI toolkits do their own bidi and
//! should not use this.

use crate::normalize::{is_arabic_char, is_arabic_mark};

pub const FSI: char = '\u{2068}';
pub const PDI: char = '\u{2069}';

/// Wrap every Arabic run of `s` in FSI…PDI. Spaces between two Arabic words
/// stay inside the run, so a multi-word phrase is isolated as one unit.
pub fn isolate_rtl(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len() + 8);
    let mut i = 0;
    while i < chars.len() {
        if !is_arabic_char(chars[i]) {
            out.push(chars[i]);
            i += 1;
            continue;
        }
        // Extend the run over Arabic chars, marks, and spaces followed by more Arabic.
        let start = i;
        let mut end = i;
        let mut j = i;
        while j < chars.len() {
            let c = chars[j];
            if is_arabic_char(c) || is_arabic_mark(c) {
                end = j + 1;
                j += 1;
            } else if c == ' ' {
                j += 1;
            } else {
                break;
            }
        }
        out.push(FSI);
        out.extend(&chars[start..end]);
        out.push(PDI);
        i = end;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wraps_arabic_runs_only() {
        assert_eq!(isolate_rtl("maison"), "maison");
        assert_eq!(
            isolate_rtl("plural of كاتب (kātib)"),
            "plural of \u{2068}كاتب\u{2069} (kātib)"
        );
    }

    #[test]
    fn multiword_run_is_one_isolate_and_trailing_space_stays_outside() {
        assert_eq!(
            isolate_rtl("ar: كتاب جديد , x"),
            "ar: \u{2068}كتاب جديد\u{2069} , x"
        );
    }
}
