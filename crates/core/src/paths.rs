//! XDG Base Directory paths. Used on Linux and, deliberately, on macOS too
//! (`~/.local/share`, `~/.cache`, not `~/Library`), like many CLI tools; no
//! `dirs` dependency needed.

use std::env;
use std::path::PathBuf;

const APP: &str = "qamus";

/// `$XDG_CACHE_HOME/qamus`, falling back to `~/.cache/qamus`.
/// Per the spec, a relative `XDG_CACHE_HOME` is ignored.
pub fn cache_dir() -> Option<PathBuf> {
    xdg_dir("XDG_CACHE_HOME", ".cache").map(|d| d.join(APP))
}

/// `$XDG_DATA_HOME/qamus`, falling back to `~/.local/share/qamus`.
/// Packs live under it. Per the spec, a relative `XDG_DATA_HOME` is ignored.
pub fn data_dir() -> Option<PathBuf> {
    xdg_dir("XDG_DATA_HOME", ".local/share").map(|d| d.join(APP))
}

/// `$XDG_STATE_HOME/qamus`, falling back to `~/.local/state/qamus`.
/// Per the spec, a relative `XDG_STATE_HOME` is ignored.
pub fn state_dir() -> Option<PathBuf> {
    xdg_dir("XDG_STATE_HOME", ".local/state").map(|d| d.join(APP))
}

/// Default lookup-history file: `<state_dir>/history.json`.
pub fn history_file() -> Option<PathBuf> {
    state_dir().map(|d| d.join("history.json"))
}

/// Default cache database location.
pub fn cache_db() -> Option<PathBuf> {
    cache_dir().map(|d| d.join("cache.sqlite3"))
}

fn xdg_dir(var: &str, home_fallback: &str) -> Option<PathBuf> {
    env::var_os(var)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| {
            env::var_os("HOME")
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .map(|h| h.join(home_fallback))
        })
}

/// Directory holding installed packs: `<data_dir>/packs`.
pub fn packs_dir() -> Option<PathBuf> {
    data_dir().map(|d| d.join("packs"))
}
