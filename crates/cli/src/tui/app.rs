//! The TUI state machine. No terminal I/O and no clock of its own: keys and
//! time come in as arguments, so every rule is unit-tested without a
//! terminal. Lookups go through [`qamus_core::Dictionary`] (packs only).

use std::time::{Duration, Instant};

use qamus_core::history::History;
use qamus_core::{
    Audio, BilingualEntry, Card, DefinitionEntry, Dictionary, LangCode, LanguageInfo, Overview,
    SuggestMatch,
};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

use crate::render::Renderer;

/// Wait after the last selection change before the entry is loaded.
pub const DEBOUNCE: Duration = Duration::from_millis(80);
/// An entry shown this long is recorded in the history.
pub const DWELL: Duration = Duration::from_secs(1);
/// Suggestions requested per keystroke.
pub const SUGGEST_LIMIT: usize = 30;
/// Longest query accepted, in characters.
const MAX_QUERY_CHARS: usize = 100;

/// "Now" for the state machine: a monotonic instant and the wall clock in
/// unix milliseconds (history timestamps).
#[derive(Clone, Copy, Debug)]
pub struct Time {
    pub at: Instant,
    pub unix_ms: i64,
}

impl Time {
    pub fn now() -> Self {
        let unix_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX));
        Self {
            at: Instant::now(),
            unix_ms,
        }
    }

    /// This time moved `d` forward (tests).
    #[cfg(test)]
    pub fn plus(self, d: Duration) -> Self {
        Self {
            at: self.at + d,
            unix_ms: self.unix_ms + i64::try_from(d.as_millis()).unwrap_or(0),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Continue,
    Quit,
    /// Ctrl+S: the runner downloads and plays this recording in the
    /// background, then calls [`App::play_finished`].
    Play(Audio),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Focus {
    Search,
    Entry,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Overview,
    /// The full bilingual entry towards the other language of the pack.
    Translate,
    Definition,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemKind {
    Recent,
    Match(SuggestMatch),
}

/// One row of the left list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub word: String,
    pub lang: LangCode,
    pub kind: ItemKind,
}

impl Item {
    pub fn is_fuzzy(&self) -> bool {
        self.kind == ItemKind::Match(SuggestMatch::Fuzzy)
    }
}

/// What the right pane shows.
pub enum Loaded {
    /// Nothing selected yet (empty history and query).
    Empty,
    Overview(Overview),
    Bilingual(BilingualEntry),
    Definition(DefinitionEntry),
    NotFound(String),
    Failed(String),
}

impl Loaded {
    fn is_entry(&self) -> bool {
        matches!(
            self,
            Loaded::Overview(_) | Loaded::Bilingual(_) | Loaded::Definition(_)
        )
    }
}

/// The entry on screen, for the "shown for a second" history rule.
struct Shown {
    word: String,
    lang: LangCode,
    since: Instant,
    recorded: bool,
}

pub struct App {
    dict: Dictionary,
    pub(super) langs: Vec<LanguageInfo>,
    pub(super) renderer: Renderer,
    pub(super) query: String,
    /// Cursor position in characters.
    pub(super) cursor: usize,
    pub(super) items: Vec<Item>,
    pub(super) selected: usize,
    /// First visible list row (set by the view).
    pub(super) list_offset: usize,
    pub(super) mode: Mode,
    pub(super) focus: Focus,
    pub(super) loaded: Loaded,
    pub(super) scroll: usize,
    /// Set by the view: the largest scroll and the lines per page.
    pub(super) max_scroll: usize,
    pub(super) page: usize,
    pub(super) help: bool,
    pub(super) no_pack: bool,
    /// One-shot message for the footer (cleared by the next key).
    pub(super) notice: Option<String>,
    /// A recording is downloading or playing (the footer says so).
    pub(super) playing: bool,
    history: History,
    recording: bool,
    history_dirty: bool,
    shown: Option<Shown>,
    load_due: Option<Instant>,
}

impl App {
    /// `dict` should be offline with the installed packs attached. `history`
    /// is what was loaded; `recording` is false for `--no-history` or when
    /// the history file could not be read (so it is never overwritten).
    pub fn new(dict: Dictionary, history: History, recording: bool, t: Time) -> Self {
        let mut langs = Vec::new();
        for p in dict.packs() {
            for l in p.languages().unwrap_or_default() {
                if !langs.iter().any(|x: &LanguageInfo| x.code == l.code) {
                    langs.push(l);
                }
            }
        }
        let no_pack = dict.packs().is_empty();
        let mut app = App {
            renderer: Renderer::new(langs.clone()),
            dict,
            langs,
            query: String::new(),
            cursor: 0,
            items: Vec::new(),
            selected: 0,
            list_offset: 0,
            mode: Mode::Overview,
            focus: Focus::Search,
            loaded: Loaded::Empty,
            scroll: 0,
            max_scroll: usize::MAX,
            page: 10,
            help: false,
            no_pack,
            notice: None,
            playing: false,
            history,
            recording,
            history_dirty: false,
            shown: None,
            load_due: None,
        };
        if !no_pack {
            app.refresh_items();
            app.load(t);
        }
        app
    }

    // ---- read access for the view and the runner --------------------------

    pub fn history(&self) -> &History {
        &self.history
    }

    /// Whether the history changed since the last call (the runner saves it).
    pub fn take_history_dirty(&mut self) -> bool {
        std::mem::take(&mut self.history_dirty)
    }

    /// Whether the entry on screen has a recording (the ♪ in the title).
    pub fn has_audio(&self) -> bool {
        match &self.loaded {
            Loaded::Overview(o) => o
                .cards
                .iter()
                .any(|c| matches!(c, Card::Definition { audio, .. } if !audio.is_empty())),
            Loaded::Bilingual(b) => !b.audio.is_empty(),
            Loaded::Definition(d) => !d.audio.is_empty(),
            _ => false,
        }
    }

    /// The runner reports the end of a playback (`Err`: the message to show).
    pub fn play_finished(&mut self, result: Result<(), String>) {
        self.playing = false;
        if let Err(e) = result {
            self.notice = Some(format!("♪ {e}"));
        }
    }

    /// Ctrl+S: the selected word's recording (BrE first), asked of the core.
    fn play_key(&mut self) -> Action {
        if self.playing {
            return Action::Continue;
        }
        let Some(item) = self.selected_item().cloned() else {
            return Action::Continue;
        };
        match self.dict.audio(&item.word, Some(&item.lang), None) {
            Ok(Some((_, _, audio))) => {
                self.playing = true;
                Action::Play(audio)
            }
            Ok(None) => {
                self.notice = Some(format!("No recording for “{}”.", item.word));
                Action::Continue
            }
            Err(e) => {
                self.notice = Some(e.to_string());
                Action::Continue
            }
        }
    }

    pub fn selected_item(&self) -> Option<&Item> {
        self.items.get(self.selected)
    }

    /// The modes that apply: the bilingual one needs a second language.
    pub fn modes(&self) -> Vec<Mode> {
        let mut m = vec![Mode::Overview];
        if self
            .selected_item()
            .is_some_and(|i| self.other_lang(&i.lang).is_some())
        {
            m.push(Mode::Translate);
        }
        m.push(Mode::Definition);
        m
    }

    /// The language the bilingual entry goes to: the first pack language that
    /// is not `lang`.
    pub fn other_lang(&self, lang: &LangCode) -> Option<LangCode> {
        self.langs
            .iter()
            .map(|l| &l.code)
            .find(|c| *c != lang)
            .cloned()
    }

    /// Title of the right pane: the current mode.
    pub fn mode_title(&self) -> String {
        match (self.mode, self.selected_item()) {
            (Mode::Overview, _) => "Overview".to_owned(),
            (Mode::Definition, _) => "Definition".to_owned(),
            (Mode::Translate, Some(i)) => match self.other_lang(&i.lang) {
                Some(to) => format!(
                    "{} → {}",
                    self.renderer.name(&i.lang),
                    self.renderer.name(&to)
                ),
                None => "Translation".to_owned(),
            },
            (Mode::Translate, None) => "Translation".to_owned(),
        }
    }

    /// Title of the left list.
    pub fn list_title(&self) -> &'static str {
        if self.query.trim().is_empty() {
            "Recent"
        } else if !self.items.is_empty() && self.items.iter().all(Item::is_fuzzy) {
            "Did you mean"
        } else {
            "Suggestions"
        }
    }

    /// When the runner must wake up next without input (debounce or dwell).
    pub fn next_deadline(&self) -> Option<Instant> {
        let dwell = self
            .shown
            .as_ref()
            .filter(|s| !s.recorded && self.recording)
            .map(|s| s.since + DWELL);
        match (self.load_due, dwell) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    // ---- time ---------------------------------------------------------------

    /// Run what is due at `t`: the debounced entry load and the history
    /// dwell rule. Returns whether the screen changed.
    pub fn tick(&mut self, t: Time) -> bool {
        let mut changed = false;
        if self.load_due.is_some_and(|d| t.at >= d) {
            self.load(t);
            changed = true;
        }
        if self.recording
            && let Some(s) = &self.shown
            && !s.recorded
            && t.at >= s.since + DWELL
        {
            self.record_shown(t);
        }
        changed
    }

    // ---- keys ---------------------------------------------------------------

    pub fn handle_key(&mut self, key: KeyEvent, t: Time) -> Action {
        if key.kind == KeyEventKind::Release {
            return Action::Continue;
        }
        self.notice = None;
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        let code = key.code;

        if ctrl && matches!(code, KeyCode::Char('c' | 'q')) {
            return Action::Quit;
        }
        if self.help {
            self.help = false;
            return Action::Continue;
        }
        if self.no_pack {
            return if code == KeyCode::Esc {
                Action::Quit
            } else {
                Action::Continue
            };
        }
        if ctrl && code == KeyCode::Char('s') {
            return self.play_key();
        }
        let typing_ok = self.focus == Focus::Entry || self.query.is_empty();
        if code == KeyCode::F(1) || (code == KeyCode::Char('?') && !ctrl && typing_ok) {
            self.help = true;
            return Action::Continue;
        }
        match code {
            KeyCode::Tab if !ctrl => self.cycle_mode(true, t),
            KeyCode::BackTab => self.cycle_mode(false, t),
            KeyCode::PageDown => self.scroll_by(self.page as isize),
            KeyCode::PageUp => self.scroll_by(-(self.page as isize)),
            KeyCode::Char('n') if ctrl => self.step(1, t),
            KeyCode::Char('p') if ctrl => self.step(-1, t),
            _ if self.focus == Focus::Entry => return self.entry_key(code, ctrl),
            KeyCode::Down => self.step(1, t),
            KeyCode::Up => self.step(-1, t),
            KeyCode::Enter => self.open(t),
            KeyCode::Esc => {
                if self.query.is_empty() {
                    return Action::Quit;
                }
                self.set_query(String::new(), t);
            }
            KeyCode::Delete if ctrl => self.remove_recent(t),
            KeyCode::Char('x') if ctrl => self.remove_recent(t),
            KeyCode::Char('u') if ctrl => self.set_query(String::new(), t),
            KeyCode::Char('w') if ctrl => self.delete_word(t),
            KeyCode::Char('a') if ctrl => self.cursor = 0,
            KeyCode::Char('e') if ctrl => self.cursor = self.query.chars().count(),
            KeyCode::Home => self.cursor = 0,
            KeyCode::End => self.cursor = self.query.chars().count(),
            KeyCode::Left => self.cursor = self.cursor.saturating_sub(1),
            KeyCode::Right => self.cursor = (self.cursor + 1).min(self.query.chars().count()),
            KeyCode::Backspace if self.cursor > 0 => {
                let at = self.byte_at(self.cursor - 1);
                self.query.remove(at);
                self.cursor -= 1;
                self.query_changed(t);
            }
            KeyCode::Delete if self.cursor < self.query.chars().count() => {
                let at = self.byte_at(self.cursor);
                self.query.remove(at);
                self.query_changed(t);
            }
            KeyCode::Char(c) if !ctrl && !alt => {
                let _ = shift;
                if self.query.chars().count() < MAX_QUERY_CHARS && !c.is_control() {
                    let at = self.byte_at(self.cursor);
                    self.query.insert(at, c);
                    self.cursor += 1;
                    self.query_changed(t);
                }
            }
            _ => {}
        }
        Action::Continue
    }

    /// Keys while the entry pane has focus.
    fn entry_key(&mut self, code: KeyCode, ctrl: bool) -> Action {
        match code {
            KeyCode::Esc => self.focus = Focus::Search,
            KeyCode::Down | KeyCode::Char('j') if !ctrl => self.scroll_by(1),
            KeyCode::Up | KeyCode::Char('k') if !ctrl => self.scroll_by(-1),
            KeyCode::Char(' ') => self.scroll_by(self.page as isize),
            KeyCode::Home | KeyCode::Char('g') => self.scroll = 0,
            KeyCode::End | KeyCode::Char('G') => self.scroll = self.max_scroll,
            _ => {}
        }
        Action::Continue
    }

    fn byte_at(&self, char_idx: usize) -> usize {
        self.query
            .char_indices()
            .nth(char_idx)
            .map_or(self.query.len(), |(i, _)| i)
    }

    fn delete_word(&mut self, t: Time) {
        let chars: Vec<char> = self.query.chars().collect();
        let mut start = self.cursor.min(chars.len());
        while start > 0 && chars[start - 1].is_whitespace() {
            start -= 1;
        }
        while start > 0 && !chars[start - 1].is_whitespace() {
            start -= 1;
        }
        if start == self.cursor {
            return;
        }
        let end = self.cursor;
        let kept: String = chars[..start].iter().chain(&chars[end..]).collect();
        self.query = kept;
        self.cursor = start;
        self.query_changed(t);
    }

    fn set_query(&mut self, q: String, t: Time) {
        self.cursor = q.chars().count();
        self.query = q;
        self.query_changed(t);
    }

    fn scroll_by(&mut self, delta: isize) {
        let target = self.scroll.saturating_add_signed(delta);
        self.scroll = target.min(self.max_scroll);
    }

    // ---- selection and loading ------------------------------------------------

    fn query_changed(&mut self, t: Time) {
        self.refresh_items();
        self.selected = 0;
        self.shown = None;
        self.scroll = 0;
        if self.items.is_empty() {
            self.load_due = None;
            self.loaded = if self.query.trim().is_empty() {
                Loaded::Empty
            } else {
                Loaded::NotFound(format!("No entry for “{}”.", self.query.trim()))
            };
        } else {
            self.load_due = Some(t.at + DEBOUNCE);
        }
    }

    /// Rebuild the list: history when the query is empty, else suggestions.
    fn refresh_items(&mut self) {
        let q = self.query.trim();
        self.items = if q.is_empty() {
            self.history
                .entries()
                .iter()
                .filter_map(|e| {
                    Some(Item {
                        word: e.word.clone(),
                        lang: e.lang.parse().ok()?,
                        kind: ItemKind::Recent,
                    })
                })
                .collect()
        } else {
            match self.dict.suggest(q, None, SUGGEST_LIMIT) {
                Ok(v) => v
                    .into_iter()
                    .map(|s| Item {
                        word: s.word,
                        lang: s.lang,
                        kind: ItemKind::Match(s.matched),
                    })
                    .collect(),
                Err(_) => Vec::new(),
            }
        };
        self.selected = self.selected.min(self.items.len().saturating_sub(1));
    }

    fn step(&mut self, delta: isize, t: Time) {
        if self.items.is_empty() {
            return;
        }
        let last = self.items.len() - 1;
        let to = self.selected.saturating_add_signed(delta).min(last);
        if to != self.selected {
            self.selected = to;
            self.selection_changed(t);
        }
    }

    fn selection_changed(&mut self, t: Time) {
        self.shown = None;
        self.scroll = 0;
        self.load_due = Some(t.at + DEBOUNCE);
        // The mode may not apply to the new item (no second language).
        if !self.modes().contains(&self.mode) {
            self.mode = Mode::Overview;
        }
    }

    fn cycle_mode(&mut self, forward: bool, t: Time) {
        let modes = self.modes();
        let i = modes.iter().position(|m| *m == self.mode).unwrap_or(0);
        let n = modes.len();
        self.mode = modes[if forward {
            (i + 1) % n
        } else {
            (i + n - 1) % n
        }];
        self.scroll = 0;
        if self.selected_item().is_some() {
            self.load(t);
        }
    }

    /// Load the selected item's entry for the current mode now.
    fn load(&mut self, t: Time) {
        self.load_due = None;
        let Some(item) = self.selected_item().cloned() else {
            self.shown = None;
            self.loaded = if self.query.trim().is_empty() {
                Loaded::Empty
            } else {
                Loaded::NotFound(format!("No entry for “{}”.", self.query.trim()))
            };
            return;
        };
        let lang = Some(&item.lang);
        let loaded = match self.mode {
            Mode::Overview => match self.dict.overview(&item.word, lang) {
                Ok(Some(o)) => Loaded::Overview(o),
                Ok(None) => Loaded::NotFound(format!("No entry for “{}”.", item.word)),
                Err(e) => Loaded::Failed(e.to_string()),
            },
            Mode::Translate => match self.other_lang(&item.lang) {
                None => Loaded::NotFound("No second language in the installed pack.".into()),
                Some(to) => match self.dict.bilingual(&item.word, &to, lang) {
                    Ok(Some(b)) => Loaded::Bilingual(b),
                    Ok(None) => Loaded::NotFound(format!(
                        "“{}” has no {} → {} entry. Tab shows the other views.",
                        item.word,
                        self.renderer.name(&item.lang),
                        self.renderer.name(&to)
                    )),
                    Err(e) => Loaded::Failed(e.to_string()),
                },
            },
            Mode::Definition => match self.dict.definition(&item.word, Some(item.lang.clone())) {
                Ok(Some(d)) => Loaded::Definition(d),
                Ok(None) => Loaded::NotFound(format!("No definition for “{}”.", item.word)),
                Err(e) => Loaded::Failed(e.to_string()),
            },
        };
        if loaded.is_entry() {
            let keep = self
                .shown
                .as_ref()
                .is_some_and(|s| s.word == item.word && s.lang == item.lang);
            if !keep {
                self.shown = Some(Shown {
                    word: item.word,
                    lang: item.lang,
                    since: t.at,
                    recorded: false,
                });
            }
        } else {
            self.shown = None;
        }
        self.loaded = loaded;
    }

    /// Enter: show the entry now, focus it and remember the word.
    fn open(&mut self, t: Time) {
        if self.items.is_empty() {
            return;
        }
        if self.load_due.is_some() {
            self.load(t);
        }
        self.focus = Focus::Entry;
        if self.shown.as_ref().is_some_and(|s| !s.recorded) {
            self.record_shown(t);
        }
    }

    fn record_shown(&mut self, t: Time) {
        if !self.recording {
            return;
        }
        if let Some(s) = &mut self.shown {
            s.recorded = true;
            if self.history.record(&s.word, s.lang.as_str(), t.unix_ms) {
                self.history_dirty = true;
            }
        }
    }

    /// Ctrl+Delete on a Recent row: forget it.
    fn remove_recent(&mut self, t: Time) {
        if !self.query.trim().is_empty() || !self.recording {
            return;
        }
        let Some(item) = self.selected_item().cloned() else {
            return;
        };
        if self.history.remove(&item.word, item.lang.as_str()) {
            self.history_dirty = true;
        }
        self.refresh_items();
        self.selection_changed(t);
        self.load(t);
    }
}
