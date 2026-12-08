//! Display-width measurement and word wrapping of styled text, for the
//! framed layout. Pure functions: styles are carried along, never measured.

use anstyle::Style;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

/// A run of text in one style.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Piece {
    pub text: String,
    pub style: Style,
}

/// One output line: pieces side by side.
pub type Line = Vec<Piece>;

pub fn piece(text: impl Into<String>, style: Style) -> Piece {
    Piece {
        text: text.into(),
        style,
    }
}

pub fn plain(text: impl Into<String>) -> Piece {
    piece(text, Style::new())
}

/// Columns the text occupies on a terminal (combining marks 0, wide 2).
pub fn width(s: &str) -> usize {
    UnicodeWidthStr::width(s)
}

pub fn line_width(line: &[Piece]) -> usize {
    line.iter().map(|p| width(&p.text)).sum()
}

/// The line as text with its styles (reset after each piece).
pub fn render_line(line: &[Piece]) -> String {
    let mut s = String::new();
    for p in line {
        s.push_str(&format!("{}{}{}", p.style, p.text, p.style.render_reset()));
    }
    s
}

/// A word: characters with their styles, and the spaces that preceded it.
struct Word {
    gap: usize,
    parts: Vec<(char, Style)>,
}

fn words(pieces: &[Piece]) -> Vec<Word> {
    let mut out: Vec<Word> = Vec::new();
    let mut gap = 0;
    let mut open = false;
    for p in pieces {
        for ch in p.text.chars() {
            if ch == ' ' {
                open = false;
                gap += 1;
            } else {
                if !open {
                    out.push(Word {
                        gap: if out.is_empty() { 0 } else { gap },
                        parts: Vec::new(),
                    });
                    gap = 0;
                    open = true;
                }
                if let Some(w) = out.last_mut() {
                    w.parts.push((ch, p.style));
                }
            }
        }
    }
    out
}

fn push_char(line: &mut Line, ch: char, style: Style) {
    match line.last_mut() {
        Some(last) if last.style == style => last.text.push(ch),
        _ => line.push(piece(ch.to_string(), style)),
    }
}

/// Spaces between two words take the style both sides share, so a styled
/// run stays one escape sequence instead of one per word.
fn push_gap(line: &mut Line, n: usize, next: Style) {
    let spaces = " ".repeat(n);
    match line.last_mut() {
        Some(last) if last.style == next || last.style == Style::new() => {
            last.text.push_str(&spaces)
        }
        _ => line.push(plain(spaces)),
    }
}

fn start_line(indent: usize) -> Line {
    if indent == 0 {
        Vec::new()
    } else {
        vec![plain(" ".repeat(indent))]
    }
}

fn char_width(c: char) -> usize {
    UnicodeWidthChar::width(c).unwrap_or(0)
}

/// Wrap `pieces` to `max` columns. The first line starts with `first_indent`
/// spaces, the others with `hang`. Words are never split unless one is wider
/// than the line. Always returns at least one line. Lines carry their indent
/// as a leading unstyled piece.
pub fn wrap(pieces: &[Piece], first_indent: usize, hang: usize, max: usize) -> Vec<Line> {
    let first_indent = first_indent.min(max.saturating_sub(1));
    let hang = hang.min(max.saturating_sub(1));
    let mut lines: Vec<Line> = Vec::new();
    let mut cur = start_line(first_indent);
    let mut cur_w = first_indent;
    let mut has_word = false;
    for word in words(pieces) {
        let ww: usize = word.parts.iter().map(|(c, _)| char_width(*c)).sum();
        let gap = if has_word { word.gap } else { 0 };
        if has_word && cur_w + gap + ww > max {
            lines.push(std::mem::replace(&mut cur, start_line(hang)));
            cur_w = hang;
            has_word = false;
        }
        if has_word {
            push_gap(&mut cur, gap, word.parts[0].1);
            cur_w += gap;
        }
        for (ch, style) in word.parts {
            let cw = char_width(ch);
            // Only a word longer than the whole line gets split.
            let line_start = if lines.is_empty() { first_indent } else { hang };
            if cur_w + cw > max && cur_w > line_start {
                lines.push(std::mem::replace(&mut cur, start_line(hang)));
                cur_w = hang;
            }
            push_char(&mut cur, ch, style);
            cur_w += cw;
        }
        has_word = true;
    }
    lines.push(cur);
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(lines: &[Line]) -> Vec<String> {
        lines
            .iter()
            .map(|l| l.iter().map(|p| p.text.as_str()).collect())
            .collect()
    }

    #[test]
    fn width_counts_columns_not_chars() {
        assert_eq!(width("run"), 3);
        // base letter + combining tilde: one column
        assert_eq!(width("n\u{303}"), 1);
        assert_eq!(width("ɹʌn"), 3);
        // CJK are two columns wide
        assert_eq!(width("日本"), 4);
    }

    #[test]
    fn wraps_at_word_boundaries() {
        let p = [plain("one two three four")];
        assert_eq!(text(&wrap(&p, 0, 0, 9)), ["one two", "three", "four"]);
        assert_eq!(text(&wrap(&p, 0, 0, 40)), ["one two three four"]);
    }

    #[test]
    fn hanging_indent_applies_to_continuation_lines() {
        let p = [plain("alpha beta gamma delta")];
        assert_eq!(
            text(&wrap(&p, 2, 4, 12)),
            ["  alpha beta", "    gamma", "    delta"]
        );
    }

    #[test]
    fn long_words_are_split_only_when_wider_than_the_line() {
        let p = [plain("ab abcdefghij cd")];
        assert_eq!(text(&wrap(&p, 0, 0, 4)), ["ab", "abcd", "efgh", "ij", "cd"]);
    }

    #[test]
    fn wide_characters_wrap_by_columns() {
        let p = [plain("日本 日本")];
        assert_eq!(text(&wrap(&p, 0, 0, 5)), ["日本", "日本"]);
    }

    #[test]
    fn styles_survive_and_words_span_pieces() {
        let b = Style::new().bold();
        let p = [piece("foo", b), plain(", "), piece("bar", b)];
        let lines = wrap(&p, 0, 0, 40);
        assert_eq!(text(&lines), ["foo, bar"]);
        assert_eq!(lines[0][0].style, b);
        // "foo," stays together when the line breaks before "bar"
        assert_eq!(text(&wrap(&p, 0, 0, 5)), ["foo,", "bar"]);
    }

    #[test]
    fn multiple_spaces_are_kept_inside_a_line_and_dropped_at_a_break() {
        let p = [plain("a  b  c")];
        assert_eq!(text(&wrap(&p, 0, 0, 40)), ["a  b  c"]);
        assert_eq!(text(&wrap(&p, 0, 0, 4)), ["a  b", "c"]);
    }

    #[test]
    fn empty_input_yields_one_empty_line() {
        assert_eq!(wrap(&[], 0, 0, 10), vec![Vec::<Piece>::new()]);
    }
}
