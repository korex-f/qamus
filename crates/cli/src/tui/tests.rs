//! State-machine tests (no terminal) and render tests (`TestBackend`) over
//! the hand-built fixture pack of qamus-core.

use std::time::{Duration, Instant};

use qamus_core::history::History;
use qamus_core::pack::testpack;
use qamus_core::{Cache, Dictionary};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

use super::app::{Action, App, DEBOUNCE, DWELL, Focus, ItemKind, Mode, Time};
use super::view;

fn dict(packs: bool) -> Dictionary {
    let d = Dictionary::new(Cache::open_in_memory().unwrap(), Vec::new()).offline(true);
    if packs {
        d.with_packs(vec![testpack::pack()])
    } else {
        d
    }
}

/// An app, its clock origin, and a way to advance the clock.
struct Rig {
    app: App,
    now: Time,
}

impl Rig {
    fn new() -> Self {
        Self::with(History::new(), true)
    }

    fn with(history: History, recording: bool) -> Self {
        let now = Time {
            at: Instant::now(),
            unix_ms: 1_000_000,
        };
        Rig {
            app: App::new(dict(true), history, recording, now),
            now,
        }
    }

    fn advance(&mut self, ms: u64) {
        self.now = self.now.plus(Duration::from_millis(ms));
        self.app.tick(self.now);
    }

    fn key(&mut self, code: KeyCode) -> Action {
        self.press(code, KeyModifiers::NONE)
    }

    fn press(&mut self, code: KeyCode, m: KeyModifiers) -> Action {
        self.app.handle_key(KeyEvent::new(code, m), self.now)
    }

    fn ctrl(&mut self, c: char) -> Action {
        self.press(KeyCode::Char(c), KeyModifiers::CONTROL)
    }

    fn type_str(&mut self, s: &str) {
        for c in s.chars() {
            self.key(KeyCode::Char(c));
        }
    }

    /// Type a query and let the debounce pass.
    fn search(&mut self, s: &str) {
        self.type_str(s);
        self.advance(DEBOUNCE.as_millis() as u64 + 1);
    }

    fn words(&self) -> Vec<String> {
        self.app.items.iter().map(|i| i.word.clone()).collect()
    }
}

fn screen(app: &mut App, w: u16, h: u16, color: bool) -> String {
    let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
    t.draw(|f| view::draw(f, app, color)).unwrap();
    let buf = t.backend().buffer();
    let mut out = String::new();
    for y in 0..buf.area.height {
        let line: String = (0..buf.area.width)
            .map(|x| buf[(x, y)].symbol().to_owned())
            .collect();
        out.push_str(line.trim_end());
        out.push('\n');
    }
    out
}

// ---- editing -----------------------------------------------------------------

#[test]
fn editing_keys() {
    let mut r = Rig::new();
    r.type_str("cour");
    assert_eq!((r.app.query.as_str(), r.app.cursor), ("cour", 4));
    r.key(KeyCode::Left);
    r.key(KeyCode::Left);
    r.key(KeyCode::Char('x'));
    assert_eq!((r.app.query.as_str(), r.app.cursor), ("coxur", 3));
    r.key(KeyCode::Backspace);
    assert_eq!(r.app.query, "cour");
    r.key(KeyCode::Delete);
    assert_eq!(r.app.query, "cor");
    r.key(KeyCode::Home);
    assert_eq!(r.app.cursor, 0);
    r.key(KeyCode::Backspace);
    assert_eq!(r.app.query, "cor");
    r.key(KeyCode::End);
    assert_eq!(r.app.cursor, 3);
    r.key(KeyCode::Delete);
    assert_eq!(r.app.query, "cor");
    r.key(KeyCode::Right);
    assert_eq!(r.app.cursor, 3);
}

#[test]
fn ctrl_w_deletes_a_word_and_ctrl_u_clears() {
    let mut r = Rig::new();
    r.type_str("ice cream");
    r.ctrl('w');
    assert_eq!(r.app.query, "ice ");
    r.ctrl('w');
    assert_eq!(r.app.query, "");
    r.type_str("élève");
    assert_eq!(r.app.cursor, 5);
    r.key(KeyCode::Left);
    r.key(KeyCode::Backspace);
    assert_eq!(r.app.query, "élèe");
    r.ctrl('u');
    assert_eq!((r.app.query.as_str(), r.app.cursor), ("", 0));
}

// ---- list and selection --------------------------------------------------------

#[test]
fn typing_lists_suggestions_and_empty_query_lists_history() {
    let mut r = Rig::new();
    assert_eq!(r.app.list_title(), "Recent");
    assert!(r.app.items.is_empty());
    r.search("cou");
    assert_eq!(r.app.list_title(), "Suggestions");
    let words = r.words();
    assert!(words.contains(&"courir".to_owned()), "{words:?}");
    assert!(words.contains(&"course".to_owned()), "{words:?}");
    r.ctrl('u');
    assert_eq!(r.app.list_title(), "Recent");
}

#[test]
fn inflections_and_fuzzy_are_marked() {
    let mut r = Rig::new();
    r.search("ran");
    assert_eq!(r.app.items[0].word, "run");
    assert_eq!(
        r.app.items[0].kind,
        ItemKind::Match(qamus_core::SuggestMatch::Inflection)
    );
    r.ctrl('u');
    r.search("curse");
    assert!(r.app.items.iter().all(|i| i.is_fuzzy()), "{:?}", r.words());
    assert_eq!(r.app.list_title(), "Did you mean");
}

#[test]
fn selection_moves_and_clamps() {
    let mut r = Rig::new();
    r.search("cou");
    let n = r.app.items.len();
    assert!(n >= 2);
    assert_eq!(r.app.selected, 0);
    r.key(KeyCode::Up);
    assert_eq!(r.app.selected, 0);
    r.key(KeyCode::Down);
    assert_eq!(r.app.selected, 1);
    r.ctrl('p');
    assert_eq!(r.app.selected, 0);
    r.ctrl('n');
    assert_eq!(r.app.selected, 1);
    for _ in 0..n + 3 {
        r.key(KeyCode::Down);
    }
    assert_eq!(r.app.selected, n - 1);
}

#[test]
fn entry_loads_after_the_debounce_only() {
    let mut r = Rig::new();
    r.type_str("run");
    assert!(matches!(r.app.loaded, super::app::Loaded::Empty));
    r.advance(10);
    assert!(matches!(r.app.loaded, super::app::Loaded::Empty));
    r.advance(DEBOUNCE.as_millis() as u64);
    assert!(matches!(r.app.loaded, super::app::Loaded::Overview(_)));
}

#[test]
fn no_match_shows_not_found() {
    let mut r = Rig::new();
    r.search("zzzzzz");
    assert!(r.app.items.is_empty());
    assert!(matches!(r.app.loaded, super::app::Loaded::NotFound(_)));
    let s = screen(&mut r.app, 100, 24, true);
    assert!(s.contains("Not found"), "{s}");
    assert!(s.contains("zzzzzz"), "{s}");
}

// ---- modes -------------------------------------------------------------------

#[test]
fn tab_cycles_modes_and_backtab_reverses() {
    let mut r = Rig::new();
    r.search("run");
    assert_eq!(r.app.mode, Mode::Overview);
    assert_eq!(r.app.mode_title(), "Overview");
    r.key(KeyCode::Tab);
    assert_eq!(r.app.mode, Mode::Translate);
    assert_eq!(r.app.mode_title(), "English → French");
    assert!(matches!(r.app.loaded, super::app::Loaded::Bilingual(_)));
    r.key(KeyCode::Tab);
    assert_eq!(r.app.mode, Mode::Definition);
    assert_eq!(r.app.mode_title(), "Definition");
    assert!(matches!(r.app.loaded, super::app::Loaded::Definition(_)));
    r.key(KeyCode::Tab);
    assert_eq!(r.app.mode, Mode::Overview);
    r.key(KeyCode::BackTab);
    assert_eq!(r.app.mode, Mode::Definition);
}

#[test]
fn translation_target_is_the_other_language_of_the_pack() {
    let mut r = Rig::new();
    r.search("courir");
    r.key(KeyCode::Tab);
    assert_eq!(r.app.mode_title(), "French → English");
    assert!(matches!(r.app.loaded, super::app::Loaded::Bilingual(_)));
}

// ---- focus and scrolling --------------------------------------------------------

#[test]
fn enter_focuses_the_entry_and_esc_returns() {
    let mut r = Rig::new();
    r.search("run");
    assert_eq!(r.app.focus, Focus::Search);
    r.key(KeyCode::Enter);
    assert_eq!(r.app.focus, Focus::Entry);
    // Typing does not edit the query while the entry has focus.
    r.key(KeyCode::Char('x'));
    assert_eq!(r.app.query, "run");
    r.key(KeyCode::Esc);
    assert_eq!(r.app.focus, Focus::Search);
    assert_eq!(r.app.query, "run");
}

#[test]
fn esc_clears_the_query_then_quits() {
    let mut r = Rig::new();
    r.search("run");
    assert_eq!(r.key(KeyCode::Esc), Action::Continue);
    assert_eq!(r.app.query, "");
    assert_eq!(r.key(KeyCode::Esc), Action::Quit);
}

#[test]
fn ctrl_c_and_ctrl_q_quit_from_anywhere() {
    let mut r = Rig::new();
    assert_eq!(r.ctrl('c'), Action::Quit);
    r.search("run");
    r.key(KeyCode::Enter);
    assert_eq!(r.ctrl('q'), Action::Quit);
    r.key(KeyCode::F(1));
    assert_eq!(r.ctrl('c'), Action::Quit);
}

#[test]
fn scrolling_follows_the_last_drawn_size() {
    let mut r = Rig::new();
    r.search("run");
    r.key(KeyCode::Tab); // bilingual: long enough to scroll in a short pane
    screen(&mut r.app, 70, 14, true);
    assert!(r.app.max_scroll > 0);
    r.key(KeyCode::PageDown);
    assert!(r.app.scroll > 0);
    r.key(KeyCode::PageUp);
    assert_eq!(r.app.scroll, 0);
    r.key(KeyCode::Enter);
    r.key(KeyCode::Char('j'));
    r.key(KeyCode::Down);
    assert_eq!(r.app.scroll, 2);
    r.key(KeyCode::Char('k'));
    assert_eq!(r.app.scroll, 1);
    r.key(KeyCode::Char('G'));
    assert_eq!(r.app.scroll, r.app.max_scroll);
    r.key(KeyCode::PageDown);
    assert_eq!(r.app.scroll, r.app.max_scroll);
    r.key(KeyCode::Char('g'));
    assert_eq!(r.app.scroll, 0);
}

#[test]
fn help_toggles() {
    let mut r = Rig::new();
    r.key(KeyCode::Char('?'));
    assert!(r.app.help);
    r.key(KeyCode::Char('x'));
    assert!(!r.app.help);
    assert_eq!(r.app.query, "", "the closing key is not typed");
    r.key(KeyCode::F(1));
    assert!(r.app.help);
    r.key(KeyCode::Esc);
    assert!(!r.app.help);
    // With a query open, `?` is just a character.
    r.type_str("ru");
    r.key(KeyCode::Char('?'));
    assert!(!r.app.help);
    assert_eq!(r.app.query, "ru?");
    r.key(KeyCode::F(1));
    assert!(r.app.help);
    // From the entry pane `?` opens it.
    r.key(KeyCode::Esc);
    r.ctrl('u');
    r.search("run");
    r.key(KeyCode::Enter);
    r.key(KeyCode::Char('?'));
    assert!(r.app.help);
}

// ---- history -----------------------------------------------------------------

fn hist(r: &Rig) -> Vec<(String, String)> {
    r.app
        .history()
        .entries()
        .iter()
        .map(|e| (e.word.clone(), e.lang.clone()))
        .collect()
}

#[test]
fn an_entry_shown_for_a_second_is_recorded() {
    let mut r = Rig::new();
    r.search("run");
    assert!(hist(&r).is_empty());
    r.advance(DWELL.as_millis() as u64 - 100);
    assert!(hist(&r).is_empty());
    r.advance(200);
    assert_eq!(hist(&r), [("run".into(), "en".into())]);
    assert!(r.app.take_history_dirty());
    assert!(!r.app.take_history_dirty());
}

#[test]
fn moving_on_before_a_second_records_nothing() {
    let mut r = Rig::new();
    r.search("cou");
    r.advance(500);
    r.key(KeyCode::Down);
    r.advance(DEBOUNCE.as_millis() as u64 + 1);
    r.advance(600);
    assert!(hist(&r).is_empty(), "the dwell restarts on a new selection");
    r.advance(500);
    assert_eq!(hist(&r).len(), 1);
}

#[test]
fn enter_records_immediately_and_dedupes_to_the_top() {
    let mut r = Rig::new();
    r.search("run");
    r.key(KeyCode::Enter);
    assert_eq!(hist(&r), [("run".into(), "en".into())]);
    r.key(KeyCode::Esc);
    r.ctrl('u');
    r.search("courir");
    r.key(KeyCode::Enter);
    r.key(KeyCode::Esc);
    r.ctrl('u');
    r.search("run");
    r.advance(10);
    r.key(KeyCode::Enter);
    assert_eq!(
        hist(&r),
        [("run".into(), "en".into()), ("courir".into(), "fr".into())]
    );
}

#[test]
fn not_found_and_no_history_record_nothing() {
    let mut r = Rig::new();
    r.search("zzzzzz");
    r.key(KeyCode::Enter);
    r.advance(2000);
    assert!(hist(&r).is_empty());

    let mut r = Rig::with(History::new(), false);
    r.search("run");
    r.key(KeyCode::Enter);
    r.advance(2000);
    assert!(hist(&r).is_empty());
    assert!(!r.app.take_history_dirty());
}

#[test]
fn recent_words_fill_the_list_and_ctrl_delete_removes_one() {
    let mut h = History::new();
    h.record("run", "en", 1);
    h.record("courir", "fr", 2);
    let mut r = Rig::with(h, true);
    assert_eq!(r.words(), ["courir", "run"]);
    assert!(matches!(r.app.loaded, super::app::Loaded::Overview(_)));
    r.key(KeyCode::Down);
    r.press(KeyCode::Delete, KeyModifiers::CONTROL);
    assert_eq!(r.words(), ["courir"]);
    assert_eq!(hist(&r), [("courir".into(), "fr".into())]);
    assert!(r.app.take_history_dirty());
    // Ctrl+X is the fallback for terminals that do not report Ctrl+Delete.
    r.ctrl('x');
    assert!(r.app.items.is_empty());
    assert!(hist(&r).is_empty());
}

#[test]
fn ctrl_delete_with_a_query_does_not_touch_history() {
    let mut h = History::new();
    h.record("run", "en", 1);
    let mut r = Rig::with(h, true);
    r.search("ru");
    r.press(KeyCode::Delete, KeyModifiers::CONTROL);
    assert_eq!(hist(&r).len(), 1);
}

#[test]
fn key_releases_are_ignored() {
    let mut r = Rig::new();
    let mut k = KeyEvent::new(KeyCode::Char('a'), KeyModifiers::NONE);
    k.kind = KeyEventKind::Release;
    r.app.handle_key(k, r.now);
    assert_eq!(r.app.query, "");
}

// ---- rendering ----------------------------------------------------------------

#[test]
fn empty_query_shows_recent() {
    let mut h = History::new();
    h.record("run", "en", 1);
    let mut r = Rig::with(h, true);
    let s = screen(&mut r.app, 100, 24, true);
    assert!(s.contains("Recent"), "{s}");
    assert!(s.contains(" run"), "{s}");
    assert!(s.contains("Overview"), "{s}");
    assert!(s.contains("? help"), "{s}");
}

#[test]
fn typing_lists_suggestions_with_language_tags() {
    let mut r = Rig::new();
    r.search("cou");
    let s = screen(&mut r.app, 100, 24, true);
    assert!(s.contains("Suggestions"), "{s}");
    assert!(s.contains("courir"), "{s}");
    assert!(s.contains("› cou"), "{s}");
    let line = s.lines().find(|l| l.contains("courir")).unwrap();
    assert!(line.contains("fr"), "{line}");
}

#[test]
fn the_selected_entry_renders_its_headword_and_senses() {
    let mut r = Rig::new();
    r.search("run");
    let s = screen(&mut r.app, 100, 30, true);
    assert!(s.contains("Overview"), "{s}");
    assert!(s.contains("run"), "{s}");
    assert!(s.contains("An act of running."), "{s}");
}

#[test]
fn tab_shows_the_bilingual_entry() {
    let mut r = Rig::new();
    r.search("run");
    r.key(KeyCode::Tab);
    let s = screen(&mut r.app, 110, 40, true);
    assert!(s.contains("English → French"), "{s}");
    assert!(s.contains("foulée"), "{s}");
    assert!(s.contains("courir"), "{s}");
    // POS letters sit in the gutter column.
    assert!(
        s.lines().any(|l| l.contains(" A ") && l.contains("noun")),
        "{s}"
    );
    assert!(s.contains("▸"), "{s}");
}

#[test]
fn entry_pane_matches_the_cli_rows_word_for_word() {
    // The pane is the CLI's laid-out rows; the words appear in the same order.
    let mut r = Rig::new();
    r.search("run");
    r.key(KeyCode::Tab);
    let s = screen(&mut r.app, 120, 60, true);
    let pos = |needle: &str| {
        s.find(needle)
            .unwrap_or_else(|| panic!("{needle} missing:\n{s}"))
    };
    assert!(pos("noun") < pos("foulée"));
    assert!(pos("foulée") < pos("transitive verb"));
    assert!(pos("transitive verb") < pos("courir"));
    assert!(pos("courir") < pos("diriger"));
}

#[test]
fn tiny_terminals_get_a_notice() {
    let mut r = Rig::new();
    let s = screen(&mut r.app, 40, 10, true);
    assert!(s.contains("Terminal too small"), "{s}");
    assert!(s.contains("40×10"), "{s}");
    let s = screen(&mut r.app, 49, 30, true);
    assert!(s.contains("Terminal too small"), "{s}");
    let s = screen(&mut r.app, 50, 12, true);
    assert!(!s.contains("Terminal too small"), "{s}");
}

#[test]
fn no_pack_shows_the_install_notice_and_still_quits() {
    let mut app = App::new(
        dict(false),
        History::new(),
        true,
        Time {
            at: Instant::now(),
            unix_ms: 0,
        },
    );
    let s = screen(&mut app, 80, 20, true);
    assert!(s.contains("No offline data installed"), "{s}");
    assert!(s.contains("qamus data install en-fr"), "{s}");
    let t = Time {
        at: Instant::now(),
        unix_ms: 0,
    };
    assert_eq!(
        app.handle_key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::NONE), t),
        Action::Continue
    );
    assert_eq!(app.query, "");
    assert_eq!(
        app.handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE), t),
        Action::Quit
    );
}

#[test]
fn help_overlay_lists_the_keys() {
    let mut r = Rig::new();
    r.key(KeyCode::Char('?'));
    let s = screen(&mut r.app, 100, 30, true);
    assert!(s.contains("Keys"), "{s}");
    assert!(s.contains("Ctrl+Delete"), "{s}");
    assert!(s.contains("Shift+Tab"), "{s}");
}

#[test]
fn no_color_keeps_modifiers_but_no_colours() {
    use ratatui::style::Color;
    let mut r = Rig::new();
    r.search("run");
    let paint = |color: bool, app: &mut App| {
        let mut t = Terminal::new(TestBackend::new(100, 30)).unwrap();
        t.draw(|f| view::draw(f, app, color)).unwrap();
        let buf = t.backend().buffer().clone();
        buf.content().iter().any(|c| c.fg != Color::Reset)
    };
    assert!(paint(true, &mut r.app));
    assert!(!paint(false, &mut r.app));
}

#[test]
fn resize_keeps_state() {
    let mut r = Rig::new();
    r.search("run");
    for (w, h) in [(120, 40), (60, 15), (50, 12), (200, 60)] {
        let s = screen(&mut r.app, w, h, true);
        assert!(s.contains("› run"), "{w}x{h}\n{s}");
    }
}

// ---- pronunciation audio ----------------------------------------------------

#[test]
fn ctrl_s_asks_the_runner_to_play_the_selected_word() {
    let mut r = Rig::new();
    r.search("run");
    let Action::Play(a) = r.ctrl('s') else {
        panic!("Ctrl+S on a word with recordings plays")
    };
    assert_eq!(a.file, "En-uk-run.ogg", "BrE first");
    assert!(r.app.playing);
    // A second press while playing is ignored.
    assert_eq!(r.ctrl('s'), Action::Continue);
    let s = screen(&mut r.app, 100, 24, true);
    assert!(s.contains("♪ playing…"), "{s}");
    // The runner reports back.
    r.app.play_finished(Ok(()));
    assert!(!r.app.playing && r.app.notice.is_none());
    r.app.play_finished(Err("no audio player found".into()));
    assert_eq!(r.app.notice.as_deref(), Some("♪ no audio player found"));
    let s = screen(&mut r.app, 100, 24, true);
    assert!(s.contains("no audio player found"), "{s}");
}

#[test]
fn ctrl_s_without_a_recording_or_selection_does_nothing_loud() {
    let mut r = Rig::new();
    assert_eq!(r.ctrl('s'), Action::Continue, "nothing selected");
    r.search("courir");
    assert_eq!(r.ctrl('s'), Action::Continue);
    assert_eq!(r.app.notice.as_deref(), Some("No recording for “courir”."));
    assert!(!r.app.playing);
    // Plain `s` still types.
    let mut r = Rig::new();
    r.key(KeyCode::Char('s'));
    assert_eq!(r.app.query, "s");
}

#[test]
fn the_title_and_footer_show_a_note_only_when_audio_exists() {
    let mut r = Rig::new();
    r.search("run");
    assert!(r.app.has_audio());
    let s = screen(&mut r.app, 120, 24, true);
    assert!(s.contains("Overview ♪"), "{s}");
    assert!(s.contains("Ctrl+S ♪"), "{s}");
    let mut r = Rig::new();
    r.search("courir");
    assert!(!r.app.has_audio());
    let s = screen(&mut r.app, 120, 24, true);
    assert!(!s.contains('♪') && !s.contains("Ctrl+S"), "{s}");
    // The help lists the key.
    r.key(KeyCode::F(1));
    assert!(screen(&mut r.app, 100, 30, true).contains("Ctrl+S"));
}

#[test]
fn playback_runs_off_the_ui_thread_through_the_backend() {
    use std::sync::{Arc, mpsc};
    let (tx, rx) = mpsc::channel();
    let ok: super::Backend = Arc::new(|a| {
        assert_eq!(a.file, "En-uk-run.ogg");
        Ok(())
    });
    let mut r = Rig::new();
    r.search("run");
    let Action::Play(a) = r.ctrl('s') else {
        panic!()
    };
    super::spawn_playback(a.clone(), &tx, &ok);
    assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), Ok(()));
    let bad: super::Backend = Arc::new(|_| Err("boom".to_owned()));
    super::spawn_playback(a, &tx, &bad);
    let res = rx.recv_timeout(Duration::from_secs(5)).unwrap();
    r.app.play_finished(res);
    assert_eq!(r.app.notice.as_deref(), Some("♪ boom"));
}
