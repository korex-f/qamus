//! The framed layout, in the visual language of `bat --style=full`: a
//! box-drawing grid with a dim gutter (section letters, sense numbers) and a
//! content column that wraps with hanging indents. Same content and order as
//! the plain layout; only the presentation differs. Colours are the 16 ANSI
//! ones so terminal themes apply.

use super::*;
use crate::wrap::{Line, Piece, line_width, piece, plain, render_line, width, wrap};

/// Gutter width of the CLI frame; the `│` and one space follow it.
pub(crate) const GUTTER: usize = 7;
const DIRECTION: Style = Style::new().fg_color(Some(anstyle::Color::Ansi(AnsiColor::Cyan)));

/// One row of a laid-out entry. The same rows feed the ANSI frame (CLI) and
/// the TUI pane, so both show identical content, order and wrapping.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Row {
    /// A horizontal rule; `┬` top, `┼` between blocks, `┴` bottom.
    Rule(char),
    /// A wrapped line with an optional gutter label (POS letter, sense number).
    Text {
        gutter: Option<(String, Style)>,
        line: Line,
    },
    /// A blank line between two overview frames.
    Gap,
    /// A dim line below the closing rule, spanning the full width.
    Footer(Line),
}

/// A laid-out entry: rows for a given `width` and `gutter`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Doc {
    pub width: usize,
    pub gutter: usize,
    pub rows: Vec<Row>,
}

impl Doc {
    /// The bat-style frame as an ANSI string.
    pub(crate) fn to_ansi(&self) -> String {
        let mut out = String::new();
        for row in &self.rows {
            match row {
                Row::Rule(joint) => {
                    let left = "─".repeat(self.gutter);
                    let right = "─".repeat(self.width.saturating_sub(self.gutter + 1));
                    let _ = writeln!(out, "{DIM}{left}{joint}{right}{DIM:#}");
                }
                Row::Text { gutter, line } => {
                    let (label, style) =
                        gutter.as_ref().map_or(("", DIM), |(l, s)| (l.as_str(), *s));
                    let lw = width(label);
                    let left = self.gutter.saturating_sub(lw) / 2;
                    let right = self.gutter.saturating_sub(lw + left);
                    let _ = write!(
                        out,
                        "{}{style}{label}{style:#}{}{DIM}│{DIM:#}",
                        " ".repeat(left),
                        " ".repeat(right)
                    );
                    if !line.is_empty() {
                        out.push(' ');
                        out.push_str(&render_line(line));
                    }
                    out.push('\n');
                }
                Row::Gap => out.push('\n'),
                Row::Footer(line) => {
                    let _ = writeln!(out, "{}", render_line(line));
                }
            }
        }
        out
    }
}

struct Frame {
    width: usize,
    gutter: usize,
    rows: Vec<Row>,
}

impl Frame {
    fn new(width: usize, gutter: usize) -> Self {
        Self {
            width,
            gutter,
            rows: Vec::new(),
        }
    }

    fn finish(self) -> Doc {
        Doc {
            width: self.width,
            gutter: self.gutter,
            rows: self.rows,
        }
    }

    /// Columns of the content column: the width minus the gutter, the `│`
    /// and the space after it.
    fn w(&self) -> usize {
        self.width.saturating_sub(self.gutter + 2)
    }

    /// `joint` is `┬` (top), `┼` (between blocks) or `┴` (bottom).
    fn rule(&mut self, joint: char) {
        self.rows.push(Row::Rule(joint));
    }

    fn row(&mut self, gutter: Option<(&str, Style)>, line: &[Piece]) {
        self.rows.push(Row::Text {
            gutter: gutter.map(|(l, st)| (l.to_owned(), st)),
            line: line.to_vec(),
        });
    }

    /// The gutter label goes on the first line only.
    fn rows(&mut self, gutter: Option<(&str, Style)>, lines: Vec<Line>) {
        for (i, line) in lines.iter().enumerate() {
            self.row(if i == 0 { gutter } else { None }, line);
        }
    }

    fn blank(&mut self) {
        self.row(None, &[]);
    }

    /// Header row: `left` (headword and IPA), `right` dim on the right edge or
    /// on the next line when it does not fit, an optional dim note, then a
    /// `┼` rule.
    fn header(&mut self, left: Vec<Piece>, right: Option<String>, note: Option<String>) {
        let w = self.w();
        let mut lines = wrap(&left, 0, 0, w);
        if let Some(r) = right {
            let tag = piece(r, DIRECTION);
            let last = lines.len() - 1;
            if !right_align(&mut lines[last], w, &tag) {
                lines.push(vec![tag]);
            }
        }
        if let Some(n) = note {
            lines.extend(wrap(&[piece(n, DIM)], 0, 0, w));
        }
        self.rows(None, lines);
        self.rule('┼');
    }

    /// Dim lines below the closing rule.
    fn footer(&mut self, text: &str) {
        for line in wrap(&[piece(text, DIM)], 2, 2, self.width) {
            self.rows.push(Row::Footer(line));
        }
    }

    fn pos_row(&mut self, index: usize, pos_label: &str, forms: &[Form], target: &str) {
        let mut pcs = vec![piece(pos_label, BOLD)];
        for (i, (label, form)) in verb_forms(forms, target).into_iter().enumerate() {
            pcs.push(plain(if i == 0 { "  " } else { " · " }));
            pcs.push(piece(label, DIM_ITALIC));
            pcs.push(plain(format!(" {form}")));
        }
        let letter = section_letter(index);
        let lines = wrap(&pcs, 0, 0, self.w());
        self.rows(Some((&letter, LETTER)), lines);
    }

    fn example(&mut self, ex: &ExamplePair, indent: usize) {
        let w = self.w();
        let pcs = vec![plain("▸ "), plain(ex.text.as_str())];
        let tag = (ex.source == ExampleSource::Tatoeba).then_some("Tatoeba");
        self.rows(None, tagged(&pcs, indent, indent + 2, w, tag));
        if let Some(t) = &ex.translation {
            let lines = wrap(&[piece(t.as_str(), DIM)], indent + 2, indent + 2, w);
            self.rows(None, lines);
        }
    }

    fn bilingual_sense(&mut self, n: usize, s: &BilingualSense) {
        let mut pcs = Vec::new();
        if let Some(ind) = &s.indicator {
            pcs.push(piece(format!("({ind})"), DIM));
            pcs.push(plain("  "));
        }
        pcs.extend(translation_pieces(&s.translations));
        if !s.collocates.is_empty() {
            pcs.push(plain("  "));
            pcs.push(piece(format!("[{}]", s.collocates.join(", ")), ITALIC));
        }
        pcs.extend(label_pieces(&sense_labels(s), &s.domains));
        let tag = (s.origin == Origin::ReverseGloss).then_some("from French entry");
        let lines = tagged(&pcs, 0, 0, self.w(), tag);
        self.rows(Some((&n.to_string(), DIM)), lines);
        for ex in s.examples.iter().take(MAX_EXAMPLES) {
            self.example(ex, 2);
        }
    }

    /// A definition sense: at the top level its number is in the gutter; a
    /// sub-sense carries its letter in the content column, indented.
    fn definition_sense(
        &mut self,
        s: &DefinitionSense,
        gutter: Option<&str>,
        sub: Option<(&str, usize)>,
        text_indent: usize,
    ) {
        let mut pcs = Vec::new();
        if let Some(q) = &s.qualifier {
            pcs.push(piece(format!("({q})"), DIM));
            pcs.push(plain("  "));
        }
        pcs.push(plain(s.gloss.as_str()));
        pcs.extend(label_pieces(&s.labels, &s.domains));
        let w = self.w();
        let lines = match sub {
            None => wrap(&pcs, text_indent, text_indent, w),
            Some((label, label_indent)) => {
                let mut with_label = vec![piece(label, DIM), plain("  ")];
                with_label.extend(pcs);
                wrap(&with_label, label_indent, text_indent, w)
            }
        };
        self.rows(gutter.map(|g| (g, DIM)), lines);
        for ex in s.examples.iter().take(MAX_EXAMPLES) {
            self.example(ex, text_indent + 2);
        }
        for (j, sub_sense) in s.subsenses.iter().enumerate() {
            let label = sub_label(j);
            let label_indent = text_indent + 2;
            let child_indent = label_indent + width(&label) + 2;
            self.definition_sense(sub_sense, None, Some((&label, label_indent)), child_indent);
        }
    }
}

fn sub_label(j: usize) -> String {
    match u8::try_from(j).ok().filter(|&n| n < 26) {
        Some(n) => ((b'a' + n) as char).to_string(),
        None => (j + 1).to_string(),
    }
}

/// Put `tag` against the right edge of the first line (else the last) when it
/// fits (two columns of air at least), else flush right on a line of its own.
fn tagged(
    pieces: &[Piece],
    first_indent: usize,
    hang: usize,
    w: usize,
    tag: Option<&str>,
) -> Vec<Line> {
    let mut lines = wrap(pieces, first_indent, hang, w);
    let Some(tag) = tag else {
        return lines;
    };
    let tag_piece = piece(tag, DIM);
    // The first line, else the last one, else trailing the text.
    let last = lines.len() - 1;
    if right_align(&mut lines[0], w, &tag_piece) || right_align(&mut lines[last], w, &tag_piece) {
        return lines;
    }
    // No room on any text line: give the tag its own line, still flush right.
    let mut own = Vec::new();
    if !right_align(&mut own, w, &tag_piece) {
        own.push(tag_piece);
    }
    lines.push(own);
    lines
}

/// Pad `line` so `tag` ends at column `w`; false (line untouched) when it
/// would leave less than two columns between them.
fn right_align(line: &mut Line, w: usize, tag: &Piece) -> bool {
    let used = line_width(line);
    let tw = width(&tag.text);
    if used + 2 + tw > w {
        return false;
    }
    line.push(plain(" ".repeat(w - used - tw)));
    line.push(tag.clone());
    true
}

fn translation_pieces(items: &[TranslationItem]) -> Vec<Piece> {
    let mut pcs = Vec::new();
    for (i, t) in items.iter().enumerate() {
        if i > 0 {
            pcs.push(plain(", "));
        }
        pcs.push(piece(t.word.as_str(), BOLD));
        if let Some(g) = &t.gender {
            pcs.push(plain(" "));
            pcs.push(piece(g.as_str(), DIM_ITALIC));
        }
        if let Some(n) = &t.note {
            pcs.push(plain(" "));
            pcs.push(piece(format!("({n})"), DIM));
        }
    }
    pcs
}

fn label_pieces(labels: &[String], domains: &[String]) -> Vec<Piece> {
    label_parts(labels, domains)
        .into_iter()
        .flat_map(|(sep, text, style)| [plain(sep), piece(text, style)])
        .collect()
}

fn head_pieces(headword: &str, prons: &[Pronunciation], audio: bool) -> Vec<Piece> {
    let mut pcs = vec![piece(headword, BOLD)];
    let ipa = ipa_inner(prons);
    if !ipa.is_empty() {
        pcs.push(plain("  "));
        pcs.push(plain(ipa));
    }
    if audio {
        pcs.push(plain("  "));
        pcs.push(piece(super::SPEAKER, DIM));
    }
    pcs
}

fn inflection_note(kind: MatchKind, query: &str, headword: &str) -> Option<String> {
    (kind == MatchKind::Inflection && query != headword)
        .then(|| format!("“{query}” is an inflected form of {headword}"))
}

// ---- entry points ------------------------------------------------------------

pub(super) fn bilingual(r: &Renderer, e: &BilingualEntry, width: usize, gutter: usize) -> Doc {
    let mut f = Frame::new(width, gutter);
    f.rule('┬');
    f.header(
        head_pieces(&e.headword, &e.pronunciations, !e.audio.is_empty()),
        Some(format!(
            "{} → {}",
            r.name(&e.source_lang),
            r.name(&e.target_lang)
        )),
        inflection_note(e.match_kind, &e.query, &e.headword),
    );
    for (i, sec) in e.sections.iter().enumerate() {
        if i > 0 {
            f.rule('┼');
        }
        f.pos_row(i, &sec.pos_label, &sec.forms, e.target_lang.as_str());
        f.blank();
        for (n, s) in sec.senses.iter().enumerate() {
            f.bilingual_sense(n + 1, s);
        }
    }
    if !e.more_examples.is_empty() {
        f.rule('┼');
        f.row(None, &[piece("More examples", DIM)]);
        for ex in e.more_examples.iter().take(MAX_MORE_EXAMPLES) {
            f.example(ex, 2);
        }
    }
    f.rule('┴');
    f.footer(&pack_footer_text(&e.pack.attribution));
    f.finish()
}

pub(super) fn definition(r: &Renderer, e: &DefinitionEntry, width: usize, gutter: usize) -> Doc {
    let mut f = Frame::new(width, gutter);
    f.rule('┬');
    f.header(
        head_pieces(&e.headword, &e.pronunciations, !e.audio.is_empty()),
        Some(format!("Definition · {}", r.name(&e.lang))),
        inflection_note(e.match_kind, &e.query, &e.headword),
    );
    for (i, sec) in e.sections.iter().enumerate() {
        if i > 0 {
            f.rule('┼');
        }
        f.pos_row(i, &sec.pos_label, &sec.forms, e.lang.as_str());
        f.blank();
        for (n, s) in sec.senses.iter().enumerate() {
            f.definition_sense(s, Some(&(n + 1).to_string()), None, 0);
        }
        if !sec.synonyms.is_empty() {
            let pcs = [
                piece("Synonyms:", DIM),
                plain(format!(" {}", sec.synonyms.join(", "))),
            ];
            let lines = wrap(&pcs, 0, 10, f.w());
            f.rows(None, lines);
        }
    }
    f.rule('┴');
    match (&e.pack, &e.provenance) {
        (Some(p), _) => f.footer(&pack_footer_text(&p.attribution)),
        (None, Some(p)) => f.footer(&rest_footer_text(p)),
        _ => {}
    }
    f.finish()
}

pub(super) fn overview(r: &Renderer, ov: &Overview, width: usize, gutter: usize) -> Doc {
    let mut f = Frame::new(width, gutter);
    let mut open = false;
    let mut first = true;
    for card in &ov.cards {
        let is_def = matches!(card, Card::Definition { .. });
        if open && is_def {
            f.rule('┴');
            f.rows.push(Row::Gap);
            open = false;
        }
        if !open {
            let (left, lang) = match card {
                Card::Definition {
                    lang,
                    headword,
                    pronunciations,
                    audio,
                    ..
                } => (
                    head_pieces(headword, pronunciations, !audio.is_empty()),
                    lang,
                ),
                Card::Synonyms { lang, .. } => (head_pieces(&ov.query, &[], false), lang),
                Card::Translation { source_lang, .. } => {
                    (head_pieces(&ov.query, &[], false), source_lang)
                }
            };
            f.rule('┬');
            f.header(left, Some(r.name(lang)), None);
            open = true;
            first = true;
        }
        if !first {
            f.rule('┼');
        }
        first = false;
        overview_card(&mut f, card);
    }
    if ov.notice.is_some() || !ov.more.is_empty() {
        if !open {
            f.rule('┬');
            f.header(head_pieces(&ov.query, &[], false), None, None);
            open = true;
        } else {
            f.rule('┼');
        }
        let w = f.w();
        if let Some(n) = &ov.notice {
            let lines = wrap(&[piece(n.as_str(), REGISTER)], 0, 0, w);
            f.rows(None, lines);
        }
        if !ov.more.is_empty() {
            let text = format!("More: {}", ov.more.join("  "));
            let lines = wrap(&[piece(text, DIM)], 0, 6, w);
            f.rows(None, lines);
        }
    }
    if open {
        f.rule('┴');
    }
    f.finish()
}

fn overview_card(f: &mut Frame, card: &Card) {
    let w = f.w();
    match card {
        Card::Definition { senses, .. } => {
            let posw = senses
                .iter()
                .map(|s| width(&s.pos_label))
                .max()
                .unwrap_or(0);
            for (k, s) in senses.iter().enumerate() {
                let mut pcs = vec![
                    piece(format!("{:<posw$}", s.pos_label), DIM_ITALIC),
                    plain("  "),
                    plain(s.gloss.as_str()),
                ];
                pcs.extend(label_pieces(&s.labels, &[]));
                let lines = wrap(&pcs, 0, posw + 2, w);
                f.rows((k == 0).then_some(("def", DIM)), lines);
            }
        }
        Card::Synonyms { words, .. } => {
            let lines = wrap(&[plain(words.join(", "))], 0, 0, w);
            f.rows(Some(("syn", DIM)), lines);
        }
        Card::Translation {
            target_lang,
            senses,
            ..
        } => {
            let label = format!("→{}", target_lang.as_str());
            let posw = senses
                .iter()
                .map(|s| width(&s.pos_label))
                .max()
                .unwrap_or(0);
            for (k, s) in senses.iter().enumerate() {
                let mut pcs = vec![
                    piece(format!("{:<posw$}", s.pos_label), DIM_ITALIC),
                    plain("  "),
                ];
                if let Some(i) = &s.indicator {
                    pcs.push(piece(format!("({i})"), DIM));
                    pcs.push(plain("  "));
                }
                pcs.extend(translation_pieces(&s.translations));
                let lines = wrap(&pcs, 0, posw + 2, w);
                f.rows((k == 0).then_some((label.as_str(), DIM)), lines);
            }
        }
    }
}
