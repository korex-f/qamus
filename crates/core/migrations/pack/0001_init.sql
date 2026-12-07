-- qamus data pack, schema v1. Read-only at runtime; written by qamus-pack.
-- PRAGMA user_version = 1 marks the schema (set at the end of this file) and
-- pack_meta('schema') repeats it. Both must equal PACK_SCHEMA_VERSION.

-- Required keys: name ('en-fr'), schema ('1'), version, built_at,
-- sources (JSON), license, attribution.
CREATE TABLE pack_meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);

CREATE TABLE languages (
  code TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  native_name TEXT NOT NULL,
  direction TEXT NOT NULL DEFAULT 'ltr' CHECK (direction IN ('ltr','rtl'))
);

-- word_norm = qamus_core::normalize::search_key(word).
CREATE TABLE headwords (
  id INTEGER PRIMARY KEY,
  lang TEXT NOT NULL,
  word TEXT NOT NULL,
  word_norm TEXT NOT NULL,
  UNIQUE (lang, word)
);
CREATE INDEX headwords_norm ON headwords (word_norm, lang);

-- Inflected forms -> lemma ("ran" -> run, "maisons" -> maison).
-- form_norm = search_key(form).
CREATE TABLE form_index (
  form_norm TEXT NOT NULL,
  headword_id INTEGER NOT NULL REFERENCES headwords(id),
  tags TEXT,
  PRIMARY KEY (form_norm, headword_id)
) WITHOUT ROWID;

-- One Kaikki line (word + pos + etymology).
CREATE TABLE pos_sections (
  id INTEGER PRIMARY KEY,
  headword_id INTEGER NOT NULL REFERENCES headwords(id),
  ord INTEGER NOT NULL,
  pos TEXT NOT NULL,          -- 'noun', 'verb', 'transitive_verb', 'plural_noun'
  pos_label TEXT NOT NULL,    -- 'noun', 'transitive verb', 'plural noun'
  etym_no INTEGER,
  head TEXT,                  -- expanded head line
  ipa TEXT,                   -- JSON [{"ipa":"/ɹʌn/","accents":["BrE","AmE"]}]
  forms TEXT                  -- JSON [{"form":"ran","tags":["past"]}]
);
CREATE INDEX pos_sections_hw ON pos_sections (headword_id, ord);

-- Monolingual senses (for a French entry the gloss is the English equivalent).
-- labels / domains: JSON arrays of strings. parent_id builds the sub-sense tree.
CREATE TABLE senses (
  id INTEGER PRIMARY KEY,
  section_id INTEGER NOT NULL REFERENCES pos_sections(id),
  parent_id INTEGER REFERENCES senses(id),
  ord INTEGER NOT NULL,
  gloss TEXT NOT NULL,
  labels TEXT,
  domains TEXT,
  qualifier TEXT,
  kaikki_id TEXT
);
CREATE INDEX senses_section ON senses (section_id, ord);

-- One equivalent in the target language. Rows of a section sharing
-- (target_lang, group_ord) form one numbered sense of the bilingual entry.
--   origin 'table'         from an English entry's translation table
--   origin 'reverse_gloss' derived from a French entry whose English gloss
--                          equals the headword; stored on the English
--                          headword's section of the same POS
--   origin 'gloss'         FR->EN: a French entry's English glosses, one group
--                          per French sense; indicator = qualifier/parenthetical
CREATE TABLE translations (
  id INTEGER PRIMARY KEY,
  section_id INTEGER NOT NULL REFERENCES pos_sections(id),
  sense_id INTEGER REFERENCES senses(id),   -- attached source-language sense (labels/domains)
  group_ord INTEGER NOT NULL,
  ord INTEGER NOT NULL,
  indicator TEXT,                           -- OH sense indicator; one numbered sense per group
  target_lang TEXT NOT NULL,
  word TEXT NOT NULL,
  word_norm TEXT NOT NULL,
  gender TEXT,                              -- 'm', 'f', 'pl', 'm/f'
  labels TEXT,
  note TEXT,
  collocates TEXT,                          -- JSON array, heuristic
  origin TEXT NOT NULL CHECK (origin IN ('table','reverse_gloss','gloss')),
  origin_sense_id INTEGER REFERENCES senses(id)  -- reverse_gloss/gloss: sense it came from
);
CREATE INDEX translations_section ON translations (section_id, target_lang, group_ord, ord);
CREATE INDEX translations_rev ON translations (word_norm, target_lang);

-- An example attaches to a translation (translation_id), to a sense
-- (sense_id), or only to a section with matched='headword' (the "more
-- examples" pool).
CREATE TABLE examples (
  id INTEGER PRIMARY KEY,
  sense_id INTEGER REFERENCES senses(id),
  translation_id INTEGER REFERENCES translations(id),
  section_id INTEGER REFERENCES pos_sections(id),
  ord INTEGER NOT NULL,
  text TEXT NOT NULL,
  text_lang TEXT NOT NULL,
  translation TEXT,
  source TEXT NOT NULL CHECK (source IN ('wiktionary','tatoeba')),
  matched TEXT NOT NULL CHECK (matched IN ('sense','translation','headword')),
  tatoeba_id INTEGER,        -- id of `text` on Tatoeba
  author TEXT,               -- author of `text`
  tatoeba_tr_id INTEGER,     -- id of `translation` on Tatoeba
  tr_author TEXT             -- author of `translation`
);
CREATE INDEX examples_sense ON examples (sense_id);
CREATE INDEX examples_tr ON examples (translation_id);
CREATE INDEX examples_section ON examples (section_id);

CREATE TABLE synonyms (
  section_id INTEGER NOT NULL REFERENCES pos_sections(id),
  sense_id INTEGER,
  word TEXT NOT NULL
);
CREATE INDEX synonyms_section ON synonyms (section_id);

PRAGMA user_version = 1;
