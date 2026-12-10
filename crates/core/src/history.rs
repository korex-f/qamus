//! Lookup history shared by the front-ends (TUI now, GTK later).
//!
//! A [`History`] is a pure value (record, dedupe, cap, remove, clear, parse,
//! serialize); [`HistoryStore`] is the small file store around it. The file is
//! `$XDG_STATE_HOME/qamus/history.json` (default `~/.local/state/qamus/`):
//!
//! ```json
//! {"version":1,"entries":[{"word":"maison","lang":"fr","at":1765300000000}]}
//! ```
//!
//! `at` is unix milliseconds; entries are newest first. The file is treated
//! as untrusted on read: at most [`MAX_FILE_BYTES`], [`MAX_ENTRIES`] entries,
//! words of at most [`MAX_WORD_CHARS`] characters, language codes matching
//! `^[a-z]{2,3}$`; entries that fail validation are dropped. A file that
//! exists but cannot be parsed is an error, and the front-end must not save
//! over it (it reports the error once and runs without history).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::paths;

/// Largest history file read, in bytes.
pub const MAX_FILE_BYTES: u64 = 64 * 1024;
/// Entries kept.
pub const MAX_ENTRIES: usize = 100;
/// Longest word kept, in characters.
pub const MAX_WORD_CHARS: usize = 64;
/// File format version.
pub const VERSION: u32 = 1;

#[derive(Debug, thiserror::Error)]
pub enum HistoryError {
    #[error("history file {path} is not valid ({reason}); it was left untouched")]
    Invalid { path: PathBuf, reason: String },
    #[error("history I/O error on {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("cannot locate a state directory: neither XDG_STATE_HOME nor HOME is set")]
    NoStateDir,
}

/// One remembered lookup.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub word: String,
    pub lang: String,
    /// Unix milliseconds of the last time it was recorded.
    pub at: i64,
}

impl HistoryEntry {
    fn is_valid(&self) -> bool {
        valid_word(&self.word) && valid_lang(&self.lang)
    }
}

fn valid_word(w: &str) -> bool {
    !w.trim().is_empty() && w.chars().count() <= MAX_WORD_CHARS && !w.chars().any(char::is_control)
}

fn valid_lang(l: &str) -> bool {
    (2..=3).contains(&l.len()) && l.bytes().all(|b| b.is_ascii_lowercase())
}

#[derive(Deserialize)]
struct Document {
    version: u32,
    #[serde(default)]
    entries: Vec<serde_json::Value>,
}

/// Newest-first list of lookups, deduplicated by `(word, lang)`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct History {
    entries: Vec<HistoryEntry>,
}

impl History {
    pub fn new() -> Self {
        Self::default()
    }

    /// Newest first.
    pub fn entries(&self) -> &[HistoryEntry] {
        &self.entries
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Parse and validate a history document. Errors on bad JSON or an
    /// unknown version; drops invalid entries, deduplicates (the first, that
    /// is the newest, wins) and keeps at most [`MAX_ENTRIES`].
    pub fn parse(text: &str) -> Result<Self, String> {
        let doc: Document = serde_json::from_str(text).map_err(|e| e.to_string())?;
        if doc.version != VERSION {
            return Err(format!("unsupported version {}", doc.version));
        }
        let mut h = History::new();
        for v in doc.entries {
            let Ok(e) = serde_json::from_value::<HistoryEntry>(v) else {
                continue;
            };
            if e.is_valid() && !h.contains(&e.word, &e.lang) {
                h.entries.push(e);
            }
        }
        h.entries.truncate(MAX_ENTRIES);
        Ok(h)
    }

    pub fn to_json(&self) -> String {
        serde_json::json!({ "version": VERSION, "entries": self.entries }).to_string()
    }

    fn contains(&self, word: &str, lang: &str) -> bool {
        self.entries
            .iter()
            .any(|e| e.word == word && e.lang == lang)
    }

    /// Remember `(word, lang)` at `at` (unix ms): an existing entry moves to
    /// the top with the new time; the list is capped at [`MAX_ENTRIES`].
    /// Invalid words or codes are ignored. Returns whether anything changed.
    pub fn record(&mut self, word: &str, lang: &str, at: i64) -> bool {
        let e = HistoryEntry {
            word: word.trim().to_owned(),
            lang: lang.to_owned(),
            at,
        };
        if !e.is_valid() {
            return false;
        }
        self.entries
            .retain(|x| !(x.word == e.word && x.lang == e.lang));
        self.entries.insert(0, e);
        self.entries.truncate(MAX_ENTRIES);
        true
    }

    /// Forget `(word, lang)`; whether it was there.
    pub fn remove(&mut self, word: &str, lang: &str) -> bool {
        let before = self.entries.len();
        self.entries.retain(|x| !(x.word == word && x.lang == lang));
        self.entries.len() != before
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }
}

/// The history file.
#[derive(Debug, Clone)]
pub struct HistoryStore {
    path: PathBuf,
}

impl HistoryStore {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    /// The default location ([`paths::history_file`]).
    pub fn open_default() -> Result<Self, HistoryError> {
        paths::history_file()
            .map(Self::new)
            .ok_or(HistoryError::NoStateDir)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn io(&self, source: std::io::Error) -> HistoryError {
        HistoryError::Io {
            path: self.path.clone(),
            source,
        }
    }

    /// Read the file; a missing file is an empty history. An unreadable or
    /// invalid file is an error (callers must then not save over it).
    pub fn load(&self) -> Result<History, HistoryError> {
        let invalid = |reason: String| HistoryError::Invalid {
            path: self.path.clone(),
            reason,
        };
        let meta = match std::fs::metadata(&self.path) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(History::new()),
            Err(e) => return Err(self.io(e)),
        };
        if meta.len() > MAX_FILE_BYTES {
            return Err(invalid(format!("larger than {MAX_FILE_BYTES} bytes")));
        }
        let bytes = std::fs::read(&self.path).map_err(|e| self.io(e))?;
        let text = String::from_utf8(bytes).map_err(|_| invalid("not UTF-8".into()))?;
        History::parse(&text).map_err(invalid)
    }

    /// Write atomically: a temp file in the same directory, then rename.
    pub fn save(&self, history: &History) -> Result<(), HistoryError> {
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| self.io(e))?;
        }
        let tmp = self.path.with_extension("json.tmp");
        std::fs::write(&tmp, history.to_json()).map_err(|e| self.io(e))?;
        std::fs::rename(&tmp, &self.path).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            self.io(e)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (tempfile::TempDir, HistoryStore) {
        let dir = tempfile::tempdir().unwrap();
        let s = HistoryStore::new(dir.path().join("state").join("history.json"));
        (dir, s)
    }

    #[test]
    fn record_dedupes_moves_to_top_and_updates_time() {
        let mut h = History::new();
        assert!(h.record("run", "en", 1));
        assert!(h.record("maison", "fr", 2));
        assert!(h.record("run", "en", 3));
        let e = h.entries();
        assert_eq!(e.len(), 2);
        assert_eq!((e[0].word.as_str(), e[0].at), ("run", 3));
        assert_eq!(e[1].word, "maison");
        // Same word in another language is a different entry.
        h.record("run", "fr", 4);
        assert_eq!(h.entries().len(), 3);
    }

    #[test]
    fn record_caps_and_rejects_invalid() {
        let mut h = History::new();
        for i in 0..150 {
            h.record(&format!("w{i}"), "en", i);
        }
        assert_eq!(h.entries().len(), MAX_ENTRIES);
        assert_eq!(h.entries()[0].word, "w149");
        assert!(!h.record("", "en", 1));
        assert!(!h.record("   ", "en", 1));
        assert!(!h.record(&"x".repeat(65), "en", 1));
        assert!(!h.record("run", "EN", 1));
        assert!(!h.record("run", "e", 1));
        assert!(!h.record("run", "zh-hant", 1));
        assert!(!h.record("a\nb", "en", 1));
        assert_eq!(h.entries().len(), MAX_ENTRIES);
    }

    #[test]
    fn remove_and_clear() {
        let mut h = History::new();
        h.record("run", "en", 1);
        h.record("maison", "fr", 2);
        assert!(h.remove("run", "en"));
        assert!(!h.remove("run", "en"));
        assert_eq!(h.entries().len(), 1);
        h.clear();
        assert!(h.is_empty());
    }

    #[test]
    fn parse_validates_entries() {
        let text = r#"{"version":1,"entries":[
            {"word":"run","lang":"en","at":5},
            {"word":"run","lang":"en","at":1},
            {"word":"","lang":"en","at":1},
            {"word":"x","lang":"EN","at":1},
            {"word":"y","lang":"en"},
            {"word":"maison","lang":"fr","at":3}]}"#;
        let h = History::parse(text).unwrap();
        let words: Vec<&str> = h.entries().iter().map(|e| e.word.as_str()).collect();
        assert_eq!(words, ["run", "maison"]);
        assert_eq!(h.entries()[0].at, 5);
    }

    #[test]
    fn parse_caps_entries_and_rejects_bad_documents() {
        let many: Vec<String> = (0..300)
            .map(|i| format!(r#"{{"word":"w{i}","lang":"en","at":{i}}}"#))
            .collect();
        let text = format!(r#"{{"version":1,"entries":[{}]}}"#, many.join(","));
        assert_eq!(History::parse(&text).unwrap().entries().len(), MAX_ENTRIES);
        assert!(History::parse("not json").is_err());
        assert!(History::parse(r#"{"version":2,"entries":[]}"#).is_err());
        assert!(History::parse(r#"{"entries":[]}"#).is_err());
        assert!(History::parse(r#"[1,2]"#).is_err());
    }

    #[test]
    fn roundtrip_through_json() {
        let mut h = History::new();
        h.record("élève", "fr", 10);
        h.record("run", "en", 20);
        assert_eq!(History::parse(&h.to_json()).unwrap(), h);
    }

    #[test]
    fn missing_file_is_empty_and_save_creates_directories() {
        let (_d, s) = store();
        assert!(s.load().unwrap().is_empty());
        let mut h = History::new();
        h.record("run", "en", 1);
        s.save(&h).unwrap();
        assert_eq!(s.load().unwrap(), h);
        // No temp file is left behind.
        let leftovers: Vec<_> = std::fs::read_dir(s.path().parent().unwrap())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(leftovers, ["history.json"]);
    }

    #[test]
    fn unparseable_or_oversized_files_are_refused_and_kept() {
        let (_d, s) = store();
        std::fs::create_dir_all(s.path().parent().unwrap()).unwrap();
        std::fs::write(s.path(), "{ broken").unwrap();
        assert!(matches!(s.load(), Err(HistoryError::Invalid { .. })));
        assert_eq!(std::fs::read_to_string(s.path()).unwrap(), "{ broken");

        std::fs::write(s.path(), vec![b' '; MAX_FILE_BYTES as usize + 1]).unwrap();
        assert!(matches!(s.load(), Err(HistoryError::Invalid { .. })));

        std::fs::write(s.path(), [0xff, 0xfe]).unwrap();
        assert!(matches!(s.load(), Err(HistoryError::Invalid { .. })));
    }
}
