-- qamus REST cache, schema v1. Applied by cache.rs in order of file number;
-- PRAGMA user_version records the last one applied.
CREATE TABLE rest_cache (
  source     TEXT NOT NULL,      -- source id, e.g. 'wiktionary'
  title      TEXT NOT NULL,      -- exact title fetched
  status     TEXT NOT NULL CHECK (status IN ('found','not_found')),
  fetched_at INTEGER NOT NULL,   -- unix seconds
  entries    TEXT,               -- JSON array of Entry (NULL when not_found)
  PRIMARY KEY (source, title)
) WITHOUT ROWID;
