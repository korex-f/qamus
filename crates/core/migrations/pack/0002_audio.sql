-- Optional table (additive, no version bump): pronunciation recordings on
-- Wikimedia Commons, per headword. Readers check for it in sqlite_master and
-- treat a pack without it as "no audio". `file` is the Commons file name (for
-- credit); `ogg` and `mp3` are URL paths relative to
-- https://upload.wikimedia.org/wikipedia/commons/ (percent-encoded as served).
-- `accents` is a JSON array of strings (BrE, AmE, AuE, or raw tags), NULL if none.
CREATE TABLE audio (
  id INTEGER PRIMARY KEY,
  headword_id INTEGER NOT NULL REFERENCES headwords(id),
  ord INTEGER NOT NULL,
  file TEXT NOT NULL,
  ogg TEXT NOT NULL,
  mp3 TEXT NOT NULL,
  accents TEXT
);
CREATE UNIQUE INDEX audio_headword_file ON audio (headword_id, file);
