//! `qamus tui`: a full-screen, keyboard-driven dictionary over the installed
//! packs (offline only, so typing never waits on the network). Lookup logic
//! stays in `qamus-core`; [`app`] is the pure state machine, [`view`] draws
//! it, and this module owns the terminal and the event loop.

mod app;
mod view;

#[cfg(test)]
mod tests;

use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;

use anyhow::Context;
use qamus_core::history::{History, HistoryStore};
use qamus_core::{Audio, Cache, Dictionary, Pack};
use ratatui::crossterm::event::{self, Event};

use app::{Action, App, Time};

pub struct Options {
    /// Record lookups in the history file (`--no-history` turns it off).
    pub history: bool,
    /// Draw colours (else bold/dim/italic only).
    pub color: bool,
}

pub fn run(opts: Options) -> anyhow::Result<()> {
    let dict = Dictionary::new(Cache::open_in_memory()?, Vec::new())
        .with_packs(Pack::open_all().context("opening the installed data packs")?)
        .offline(true);

    // An unreadable history file is reported once and never overwritten.
    let mut notice = None;
    let mut store = None;
    let mut history = History::new();
    if opts.history {
        match HistoryStore::open_default().and_then(|s| s.load().map(|h| (s, h))) {
            Ok((s, h)) => {
                store = Some(s);
                history = h;
            }
            Err(e) => notice = Some(format!("history disabled: {e}")),
        }
    }
    let mut app = App::new(dict, history, store.is_some(), Time::now());
    app.notice = notice;

    let mut terminal = ratatui::init();
    let result = event_loop(&mut terminal, &mut app, store.as_ref(), opts.color);
    ratatui::restore();
    result
}

fn event_loop(
    terminal: &mut ratatui::DefaultTerminal,
    app: &mut App,
    store: Option<&HistoryStore>,
    color: bool,
) -> anyhow::Result<()> {
    let (tx, rx): (Sender<PlayResult>, Receiver<PlayResult>) = mpsc::channel();
    let backend: Backend = Arc::new(real_playback);
    loop {
        while let Ok(r) = rx.try_recv() {
            app.play_finished(r);
        }
        terminal.draw(|f| view::draw(f, app, color))?;
        let mut timeout = app.next_deadline().map_or(Duration::from_secs(3600), |d| {
            d.saturating_duration_since(std::time::Instant::now())
        });
        if app.playing {
            // Wake up to notice the background playback finishing.
            timeout = timeout.min(Duration::from_millis(100));
        }
        if event::poll(timeout)? {
            loop {
                if let Event::Key(k) = event::read()? {
                    match app.handle_key(k, Time::now()) {
                        Action::Quit => {
                            save_history(app, store);
                            return Ok(());
                        }
                        Action::Play(audio) => spawn_playback(audio, &tx, &backend),
                        Action::Continue => {}
                    }
                }
                // Batch whatever else is already waiting into one redraw.
                if !event::poll(Duration::ZERO)? {
                    break;
                }
            }
        }
        app.tick(Time::now());
        save_history(app, store);
    }
}

type PlayResult = Result<(), String>;
/// Downloads and plays one recording (swapped for a mock in tests).
type Backend = Arc<dyn Fn(&Audio) -> PlayResult + Send + Sync>;

/// Find a player, fetch the file (network allowed unless `$QAMUS_OFFLINE`)
/// and play it. Runs on a worker thread.
fn real_playback(audio: &Audio) -> PlayResult {
    let player = crate::play::require_player().map_err(|e| e.to_string())?;
    let offline = crate::resolve_offline(false, std::env::var("QAMUS_OFFLINE").ok().as_deref());
    crate::play::play(audio, player, offline).map_err(|e| crate::render::error_text(&e))
}

/// Run `backend` on a thread so the UI never blocks; the result comes back
/// through `tx`.
fn spawn_playback(audio: Audio, tx: &Sender<PlayResult>, backend: &Backend) {
    let (tx, backend) = (tx.clone(), Arc::clone(backend));
    std::thread::spawn(move || {
        let _ = tx.send(backend(&audio));
    });
}

fn save_history(app: &mut App, store: Option<&HistoryStore>) {
    if app.take_history_dirty()
        && let Some(s) = store
        && let Err(e) = s.save(app.history())
    {
        app.notice = Some(format!("could not save the history: {e}"));
    }
}
