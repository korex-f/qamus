//! Drawing: turns the [`App`] state into ratatui widgets. The entry pane is
//! the CLI's own laid-out rows (`render::Doc`) with the styles converted, so
//! content, order and wrapping match the framed CLI output.

use anstyle::{AnsiColor, Effects};
use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Paragraph};
use unicode_width::UnicodeWidthStr;

use super::app::{App, Focus, Item, Loaded};
use crate::render::{Doc, Row};

/// Smallest usable terminal.
pub const MIN_COLS: u16 = 50;
pub const MIN_ROWS: u16 = 12;
/// Gutter column of the entry pane (POS letters, sense numbers, card labels).
const GUTTER: usize = 5;

/// Keys listed by the help overlay.
pub const HELP: &[(&str, &str)] = &[
    ("type", "search; suggestions update live"),
    ("↑ ↓  Ctrl+N Ctrl+P", "move the selection"),
    ("Tab  Shift+Tab", "next / previous view"),
    ("Enter", "open the entry (focus it, remember the word)"),
    ("PgUp  PgDn", "scroll the entry"),
    ("j k ↑ ↓  g G  Space", "scroll when the entry has focus"),
    ("Esc", "back to the search; clears it; quits when empty"),
    ("Ctrl+U  Ctrl+W", "clear the line / delete a word"),
    ("Ctrl+Delete  Ctrl+X", "forget the selected Recent word"),
    ("? or F1", "this help (? types while a query is open)"),
    (
        "Ctrl+S",
        "play the pronunciation (♪ in the title when there is one)",
    ),
    ("Ctrl+C  Ctrl+Q", "quit"),
];

/// ratatui style from an anstyle one. Without `color`, only the text
/// effects are kept (monochrome: bold, dim, italic, underline).
pub fn style(s: anstyle::Style, color: bool) -> Style {
    let mut out = Style::new();
    let fx = s.get_effects();
    for (effect, m) in [
        (Effects::BOLD, Modifier::BOLD),
        (Effects::DIMMED, Modifier::DIM),
        (Effects::ITALIC, Modifier::ITALIC),
        (Effects::UNDERLINE, Modifier::UNDERLINED),
    ] {
        if fx.contains(effect) {
            out = out.add_modifier(m);
        }
    }
    if color && let Some(anstyle::Color::Ansi(c)) = s.get_fg_color() {
        out = out.fg(ansi(c));
    }
    out
}

fn ansi(c: AnsiColor) -> Color {
    match c {
        AnsiColor::Black => Color::Black,
        AnsiColor::Red => Color::Red,
        AnsiColor::Green => Color::Green,
        AnsiColor::Yellow => Color::Yellow,
        AnsiColor::Blue => Color::Blue,
        AnsiColor::Magenta => Color::Magenta,
        AnsiColor::Cyan => Color::Cyan,
        AnsiColor::White => Color::Gray,
        AnsiColor::BrightBlack => Color::DarkGray,
        AnsiColor::BrightRed => Color::LightRed,
        AnsiColor::BrightGreen => Color::LightGreen,
        AnsiColor::BrightYellow => Color::LightYellow,
        AnsiColor::BrightBlue => Color::LightBlue,
        AnsiColor::BrightMagenta => Color::LightMagenta,
        AnsiColor::BrightCyan => Color::LightCyan,
        AnsiColor::BrightWhite => Color::White,
    }
}

const DIM: Style = Style::new().add_modifier(Modifier::DIM);
const BOLD: Style = Style::new().add_modifier(Modifier::BOLD);
const SELECTED: Style = Style::new().add_modifier(Modifier::REVERSED);

fn accent(color: bool) -> Style {
    if color {
        Style::new().fg(Color::Cyan).add_modifier(Modifier::BOLD)
    } else {
        BOLD
    }
}

/// A pane border: accented when focused, dim otherwise.
fn pane<'a>(title: String, focused: bool, color: bool) -> Block<'a> {
    Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(if focused { accent(color) } else { DIM })
        .title(Span::styled(
            format!(" {title} "),
            if focused { accent(color) } else { BOLD },
        ))
}

pub fn draw(f: &mut Frame, app: &mut App, color: bool) {
    let area = f.area();
    if area.width < MIN_COLS || area.height < MIN_ROWS {
        let msg = format!(
            "Terminal too small\n{}×{} (need at least {MIN_COLS}×{MIN_ROWS})",
            area.width, area.height
        );
        centered_text(f, area, &msg, BOLD);
        return;
    }
    if app.no_pack {
        let msg = "No offline data installed.\n\n\
                   Run  qamus data install en-fr  in a shell,\n\
                   then open the TUI again.\n\n\
                   Esc or Ctrl+C quits.";
        centered_text(f, area, msg, Style::new());
        return;
    }
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(1),
            Constraint::Length(1),
        ])
        .split(area);
    draw_search(f, rows[0], app, color);
    let list_w = (area.width / 3).clamp(20, 36);
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Length(list_w), Constraint::Min(1)])
        .split(rows[1]);
    draw_list(f, cols[0], app, color);
    draw_entry(f, cols[1], app, color);
    draw_footer(f, rows[2], app);
    if app.help {
        draw_help(f, area, color);
    }
}

fn centered_text(f: &mut Frame, area: Rect, text: &str, st: Style) {
    let lines = text.lines().count() as u16;
    let y = area.y + area.height.saturating_sub(lines) / 2;
    let r = Rect::new(area.x, y, area.width, lines.min(area.height));
    f.render_widget(
        Paragraph::new(text.to_owned())
            .style(st)
            .alignment(Alignment::Center),
        r,
    );
}

fn draw_search(f: &mut Frame, area: Rect, app: &App, color: bool) {
    let focused = app.focus == Focus::Search && !app.help;
    let block = pane("qamus".to_owned(), focused, color);
    let inner = block.inner(area);
    f.render_widget(block, area);
    let avail = usize::from(inner.width).saturating_sub(2);
    let chars: Vec<char> = app.query.chars().collect();
    let cursor = app.cursor.min(chars.len());
    let cols = |s: &[char]| UnicodeWidthStr::width(s.iter().collect::<String>().as_str());
    let mut start = 0;
    while start < cursor && cols(&chars[start..cursor]) >= avail.max(1) {
        start += 1;
    }
    let shown: String = chars[start..].iter().collect();
    let mut spans = vec![Span::styled("› ", accent(color))];
    if chars.is_empty() {
        spans.push(Span::styled("type a word…", DIM));
    } else {
        spans.push(Span::raw(shown));
    }
    f.render_widget(Paragraph::new(Line::from(spans)), inner);
    if focused {
        let x = inner.x + 2 + cols(&chars[start..cursor]) as u16;
        f.set_cursor_position((x.min(inner.right().saturating_sub(1)), inner.y));
    }
}

fn item_line(item: &Item, width: usize, selected: bool) -> Line<'static> {
    let tag = item.lang.as_str();
    let room = width.saturating_sub(tag.len() + 2);
    let mut word = String::new();
    let mut used = 0;
    for ch in item.word.chars() {
        let w = unicode_width::UnicodeWidthChar::width(ch).unwrap_or(0);
        if used + w > room {
            word.push('…');
            used += 1;
            break;
        }
        word.push(ch);
        used += w;
    }
    let pad = width.saturating_sub(used + tag.len() + 1);
    let base = if item.is_fuzzy() { DIM } else { Style::new() };
    let tag_style = DIM;
    let spans = vec![
        Span::styled(format!(" {word}"), base),
        Span::styled(" ".repeat(pad), base),
        Span::styled(tag.to_owned(), tag_style),
    ];
    let line = Line::from(spans);
    if selected {
        line.patch_style(SELECTED)
    } else {
        line
    }
}

fn draw_list(f: &mut Frame, area: Rect, app: &mut App, color: bool) {
    let title = app.list_title().to_owned();
    let block = pane(title, false, color);
    let inner = block.inner(area);
    let block = if app.list_title() == "Recent" || app.list_title() == "Did you mean" {
        // Quiet titles for the history and the spelling suggestions.
        block.title_style(DIM)
    } else {
        block
    };
    f.render_widget(block, area);
    let h = usize::from(inner.height);
    if h == 0 {
        return;
    }
    if app.selected < app.list_offset {
        app.list_offset = app.selected;
    } else if app.selected >= app.list_offset + h {
        app.list_offset = app.selected + 1 - h;
    }
    let w = usize::from(inner.width);
    if app.items.is_empty() {
        let hint = if app.query.trim().is_empty() {
            " No recent words"
        } else {
            " No match"
        };
        f.render_widget(Paragraph::new(Span::styled(hint, DIM)), inner);
        return;
    }
    let lines: Vec<Line> = app
        .items
        .iter()
        .enumerate()
        .skip(app.list_offset)
        .take(h)
        .map(|(i, it)| item_line(it, w, i == app.selected))
        .collect();
    f.render_widget(Paragraph::new(lines), inner);
}

/// The rows of a laid-out entry as ratatui lines (rules and footer included).
pub fn doc_lines(doc: &Doc, color: bool) -> Vec<Line<'static>> {
    let mut out: Vec<Line<'static>> = Vec::new();
    for row in &doc.rows {
        match row {
            // The pane border replaces the frame's top and bottom rules.
            Row::Rule('┬' | '┴') => {}
            Row::Rule(_) => out.push(Line::styled("─".repeat(doc.width), DIM)),
            Row::Gap => out.push(Line::default()),
            Row::Footer(line) => out.push(spans_line(Vec::new(), line, color)),
            Row::Text { gutter, line } => {
                let (label, st) = gutter
                    .as_ref()
                    .map_or(("", anstyle::Style::new().dimmed()), |(l, s)| {
                        (l.as_str(), *s)
                    });
                let lw = UnicodeWidthStr::width(label);
                let left = doc.gutter.saturating_sub(lw) / 2;
                let right = doc.gutter.saturating_sub(lw + left) + 2;
                let head = vec![
                    Span::raw(" ".repeat(left)),
                    Span::styled(label.to_owned(), style(st, color)),
                    Span::raw(" ".repeat(right)),
                ];
                out.push(spans_line(head, line, color));
            }
        }
    }
    out
}

fn spans_line(
    mut spans: Vec<Span<'static>>,
    line: &[crate::wrap::Piece],
    color: bool,
) -> Line<'static> {
    spans.extend(
        line.iter()
            .map(|p| Span::styled(p.text.clone(), style(p.style, color))),
    );
    Line::from(spans)
}

/// Lines for the right pane at `width` columns.
fn entry_lines(app: &App, width: usize, color: bool) -> Vec<Line<'static>> {
    let r = &app.renderer;
    let w = width.max(24);
    let msg = |text: String, st: Style| {
        let mut v = vec![Line::default()];
        v.extend(text.lines().map(|l| Line::styled(format!(" {l}"), st)));
        v
    };
    match &app.loaded {
        Loaded::Empty => msg(
            "Type a word to search.\nRecent words appear on the left.\nPress ? for the keys."
                .into(),
            DIM,
        ),
        Loaded::NotFound(t) => {
            let mut v = vec![Line::default(), Line::styled(" Not found", BOLD)];
            v.extend(msg(t.clone(), Style::new()));
            v
        }
        Loaded::Failed(t) => msg(
            format!("Error: {t}"),
            if color {
                Style::new().fg(Color::Red)
            } else {
                BOLD
            },
        ),
        Loaded::Overview(o) => doc_lines(&r.overview_doc(o, w, GUTTER), color),
        Loaded::Bilingual(b) => doc_lines(&r.bilingual_doc(b, w, GUTTER), color),
        Loaded::Definition(d) => doc_lines(&r.definition_doc(d, w, GUTTER), color),
    }
}

fn draw_entry(f: &mut Frame, area: Rect, app: &mut App, color: bool) {
    let focused = app.focus == Focus::Entry && !app.help;
    let mut title = app.mode_title();
    if app.has_audio() {
        title.push_str(" ♪");
    }
    let mut block = pane(title, focused, color);
    let inner = block.inner(area);
    let lines = entry_lines(app, usize::from(inner.width).saturating_sub(1), color);
    let h = usize::from(inner.height);
    app.max_scroll = lines.len().saturating_sub(h);
    app.page = h.saturating_sub(1).max(1);
    app.scroll = app.scroll.min(app.max_scroll);
    if app.max_scroll > 0 {
        let pos = format!(" {}/{} ", app.scroll + 1, app.max_scroll + 1);
        block = block.title(Line::styled(pos, DIM).alignment(Alignment::Right));
    }
    f.render_widget(block, area);
    let scroll = u16::try_from(app.scroll).unwrap_or(u16::MAX);
    f.render_widget(Paragraph::new(lines).scroll((scroll, 0)), inner);
}

fn draw_footer(f: &mut Frame, area: Rect, app: &App) {
    if let Some(n) = &app.notice {
        let line = Line::styled(format!(" {n}"), Style::new().fg(Color::Yellow));
        f.render_widget(Paragraph::new(line), area);
        return;
    }
    if app.playing {
        f.render_widget(Paragraph::new(Span::styled(" ♪ playing…", BOLD)), area);
        return;
    }
    let keys = match app.focus {
        Focus::Search => {
            " ↑↓ select  Tab view  Enter open  PgUp/PgDn scroll  ? help  Esc clear/quit"
        }
        Focus::Entry => " j/k scroll  PgUp/PgDn page  Tab view  Esc back to search  ? help",
    };
    let keys = if app.has_audio() {
        keys.replacen("? help", "Ctrl+S ♪  ? help", 1)
    } else {
        keys.to_owned()
    };
    f.render_widget(Paragraph::new(Span::styled(keys, DIM)), area);
}

fn draw_help(f: &mut Frame, area: Rect, color: bool) {
    let key_w = HELP
        .iter()
        .map(|(k, _)| UnicodeWidthStr::width(*k))
        .max()
        .unwrap_or(0);
    let mut lines = vec![Line::default()];
    for (k, d) in HELP {
        let pad = key_w - UnicodeWidthStr::width(*k);
        lines.push(Line::from(vec![
            Span::styled(format!(" {k}{}  ", " ".repeat(pad)), accent(color)),
            Span::raw((*d).to_owned()),
        ]));
    }
    lines.push(Line::default());
    lines.push(Line::styled(" any key closes this help", DIM));
    let w = (key_w
        + 2
        + HELP
            .iter()
            .map(|(_, d)| d.chars().count())
            .max()
            .unwrap_or(0)
        + 3)
    .min(usize::from(area.width)) as u16;
    let h = (lines.len() as u16 + 2).min(area.height);
    let r = Rect::new(
        area.x + (area.width - w) / 2,
        area.y + (area.height - h) / 2,
        w,
        h,
    );
    f.render_widget(Clear, r);
    f.render_widget(
        Paragraph::new(lines).block(pane("Keys".to_owned(), true, color)),
        r,
    );
}
