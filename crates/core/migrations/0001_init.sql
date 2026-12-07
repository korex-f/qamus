-- qamus cache / offline store, schema v1.
-- Rationale lives in CLAUDE.md ("Cache schema"). Applied by cache.rs in
-- order of file number; PRAGMA user_version records the last one applied.

-- One row per provider or dataset. kind=online rows are a TTL cache and are
-- wiped by `qamus cache clear`; kind=offline rows are installed data packs.
CREATE TABLE sources (
  id          INTEGER PRIMARY KEY,
  name        TEXT NOT NULL UNIQUE,      -- 'wiktionary', 'wiktionary/translations', 'kaikki-fr'
  kind        TEXT NOT NULL CHECK (kind IN ('online', 'offline')),
  version     TEXT,                      -- dataset version (Kaikki dump date); NULL online
  imported_at INTEGER                    -- unix seconds; offline imports
);

-- One headword x language x part of speech (x etymology). Mirrors a
-- wiktextract JSONL line (word, lang_code, pos, etymology_number).
CREATE TABLE entries (
  id         INTEGER PRIMARY KEY,
  source_id  INTEGER NOT NULL REFERENCES sources(id) ON DELETE CASCADE,
  word       TEXT NOT NULL,              -- page title / Kaikki "word", as upstream has it
  word_norm  TEXT NOT NULL,              -- search_key(word): lowercase, tashkeel/tatweel stripped
  lang       TEXT NOT NULL,              -- 'en' | 'fr' | 'ar'
  pos        TEXT NOT NULL,              -- normalized: 'noun', 'proper_noun'
  pos_label  TEXT NOT NULL,              -- upstream label: 'Proper noun'
  ety_index  INTEGER NOT NULL DEFAULT 0, -- Kaikki etymology_number; 0 for REST
  ord        INTEGER NOT NULL,           -- display order within the page
  extra      TEXT                        -- JSON for Kaikki extras (forms, sounds, head_templates)
);
CREATE INDEX entries_norm ON entries (word_norm, lang);
CREATE INDEX entries_word ON entries (source_id, word);

-- Senses form a tree: REST <ol><li> sub-senses and Kaikki nested glosses.
CREATE TABLE senses (
  id        INTEGER PRIMARY KEY,
  entry_id  INTEGER NOT NULL REFERENCES entries(id) ON DELETE CASCADE,
  parent_id INTEGER REFERENCES senses(id) ON DELETE CASCADE,
  ord       INTEGER NOT NULL,
  gloss     TEXT NOT NULL,               -- clean text, no markup
  tags      TEXT                         -- JSON array, e.g. ["transitive"]; NULL when none
);
CREATE INDEX senses_entry ON senses (entry_id, ord);

CREATE TABLE examples (
  id          INTEGER PRIMARY KEY,
  sense_id    INTEGER NOT NULL REFERENCES senses(id) ON DELETE CASCADE,
  ord         INTEGER NOT NULL,
  text        TEXT NOT NULL,
  translation TEXT                       -- REST parsedExamples.translation / Kaikki "english"
);
CREATE INDEX examples_sense ON examples (sense_id, ord);

-- English word (entry) -> target-language equivalents. Filled from
-- Wiktionary wikitext now, Kaikki "translations" later.
-- target_lang 'en' with tags ["see"] is a pointer to another English
-- entry whose table covers this sense ({{trans-see}}).
CREATE TABLE translations (
  id               INTEGER PRIMARY KEY,
  entry_id         INTEGER NOT NULL REFERENCES entries(id) ON DELETE CASCADE,
  sense_id         INTEGER REFERENCES senses(id) ON DELETE SET NULL, -- when resolvable (Kaikki)
  group_ord        INTEGER NOT NULL,     -- order of the sense group on the page
  ord              INTEGER NOT NULL,     -- order within the group
  sense_hint       TEXT,                 -- trans-top gloss / Kaikki "sense"
  target_lang      TEXT NOT NULL,
  target_word      TEXT NOT NULL,
  target_word_norm TEXT NOT NULL,        -- search_key(target_word): reverse lookup AR/FR -> EN
  alt              TEXT,                 -- display form if different from the lemma
  roman            TEXT,                 -- transliteration
  tags             TEXT                  -- JSON array: gender, ["see"]
);
CREATE INDEX translations_fwd ON translations (entry_id, target_lang);
CREATE INDEX translations_rev ON translations (target_word_norm, target_lang);

-- Online-cache bookkeeping: one row per fetched title, incl. negative hits.
CREATE TABLE lookups (
  source_id  INTEGER NOT NULL REFERENCES sources(id) ON DELETE CASCADE,
  query      TEXT NOT NULL,              -- exact title requested upstream
  status     TEXT NOT NULL CHECK (status IN ('found', 'not_found')),
  fetched_at INTEGER NOT NULL,           -- unix seconds
  PRIMARY KEY (source_id, query)
) WITHOUT ROWID;
