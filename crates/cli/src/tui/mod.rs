//! `qamus tui`: a full-screen, keyboard-driven dictionary over the installed
//! packs (offline only, so typing never waits on the network). Lookup logic
//! stays in `qamus-core`; [`app`] is the pure state machine, [`view`] draws
//! it, and this module owns the terminal and the event loop.

mod app;
mod view;

#[cfg(test)]
mod tests;

use std::time::Duration;

use anyhow::Context;
use qamus_core::history::{History, HistoryStore};
use qamus_core::{Cache, Dictionary, Pack};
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
    loop {
        terminal.draw(|f| view::draw(f, app, color))?;
        let timeout = app.next_deadline().map_or(Duration::from_secs(3600), |d| {
            d.saturating_duration_since(std::time::Instant::now())
        });
        if event::poll(timeout)? {
            loop {
                if let Event::Key(k) = event::read()?
                    && app.handle_key(k, Time::now()) == Action::Quit
                {
                    save_history(app, store);
                    return Ok(());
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

fn save_history(app: &mut App, store: Option<&HistoryStore>) {
    if app.take_history_dirty()
        && let Some(s) = store
        && let Err(e) = s.save(app.history())
    {
        app.notice = Some(format!("could not save the history: {e}"));
    }
}
