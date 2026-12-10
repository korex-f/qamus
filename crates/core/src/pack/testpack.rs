//! A tiny hand-built pack mimicking "run", "courir" and "course".

use rusqlite::Connection;

use super::{PACK_SCHEMA_SQL, Pack};

/// Create the schema plus fixture rows in an in-memory database.
pub(crate) fn connection() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(PACK_SCHEMA_SQL).unwrap();
    conn.execute_batch(DATA).unwrap();
    conn
}

pub fn pack() -> Pack {
    Pack::from_connection(connection()).unwrap()
}

const DATA: &str = r#"
INSERT INTO pack_meta VALUES
  ('name','en-fr'),('schema','1'),('version','2026.10.01'),('built_at','2026-12-07'),
  ('sources','{}'),('license','CC BY-SA 4.0'),('attribution','Wiktionary contributors; Tatoeba');
INSERT INTO languages VALUES ('en','English','English','ltr'),('fr','French','Français','ltr');

INSERT INTO headwords (id, lang, word, word_norm) VALUES
  (1,'en','run','run'),
  (2,'fr','courir','courir'),
  (3,'fr','course','course'),
  (4,'en','course','course');
INSERT INTO form_index VALUES ('ran',1,'past'),('runs',1,'present');

INSERT INTO pos_sections (id, headword_id, ord, pos, pos_label, ipa, forms) VALUES
  (1,1,0,'noun','noun','[{"ipa":"/ɹʌn/","accents":["Received-Pronunciation","General-American"]}]',NULL),
  (2,1,1,'transitive_verb','transitive verb','[{"ipa":"/ɹʌn/","accents":["BrE","AmE"]},{"ipa":"/ɹɐn/","accents":["Australia"]}]',
     '[{"form":"ran","tags":["past"]},{"form":"run","tags":["past","participle"]}]'),
  (3,2,0,'verb','verb','[{"ipa":"/ku.ʁiʁ/"}]',NULL),
  (4,3,0,'noun','noun','[{"ipa":"/kuʁs/"}]',NULL),
  (5,4,0,'noun','noun',NULL,NULL);

INSERT INTO senses (id, section_id, parent_id, ord, gloss, labels, domains, qualifier) VALUES
  (1,1,NULL,0,'An act of running.','["countable","North-America","usually","by-personal-gender"]','["Natural-sciences","natural sciences","north-america"]',NULL),
  (2,1,NULL,1,'A period of continuous operation.',NULL,'["computing"]',NULL),
  (3,2,NULL,0,'To move swiftly on foot.','["transitive"]',NULL,NULL),
  (4,2,NULL,1,'To manage or operate.','["informal"]','["business"]','of a business'),
  (5,2,3,0,'To cover (a distance) by running.',NULL,NULL,NULL),
  (6,2,3,1,'To compete in (a race).',NULL,'["sports"]',NULL),
  (7,3,NULL,0,'to run','["intransitive"]',NULL,NULL),
  (8,3,NULL,1,'to flow','["intransitive"]',NULL,'of liquids'),
  (9,4,NULL,0,'run, running; race','["feminine"]',NULL,NULL);

-- EN->FR: run (noun)
INSERT INTO translations (id, section_id, sense_id, group_ord, ord, indicator, target_lang, word, word_norm, gender, labels, note, collocates, origin, origin_sense_id) VALUES
  (1,1,1,0,0,'act of running','fr','foulée','foulee','f','["feminine","plural-only"]',NULL,NULL,'table',NULL),
  (2,1,1,0,1,'act of running','fr','élan','elan','m',NULL,'in sport',NULL,'table',NULL),
  (3,1,NULL,1,0,' Translations ','fr','course','course','f',NULL,NULL,NULL,'reverse_gloss',9);
-- EN->FR: run (transitive verb)
INSERT INTO translations (id, section_id, sense_id, group_ord, ord, indicator, target_lang, word, word_norm, gender, labels, note, collocates, origin, origin_sense_id) VALUES
  (4,2,3,0,0,'move quickly on foot','fr','courir','courir',NULL,'["transitive"]',NULL,'["a distance"]','table',NULL),
  (5,2,4,1,0,'manage','fr','diriger','diriger',NULL,'["figurative"]',NULL,'["a business"]','table',NULL),
  (6,2,4,1,1,'manage','fr','gérer','gerer',NULL,NULL,NULL,NULL,'table',NULL);
-- FR->EN: courir, course
INSERT INTO translations (id, section_id, sense_id, group_ord, ord, indicator, target_lang, word, word_norm, gender, labels, note, collocates, origin, origin_sense_id) VALUES
  (7,3,7,0,0,NULL,'en','run','run',NULL,NULL,NULL,NULL,'gloss',7),
  (8,3,8,1,0,'of liquids','en','flow','flow',NULL,NULL,NULL,NULL,'gloss',8),
  (9,4,9,0,0,NULL,'en','run','run',NULL,NULL,NULL,NULL,'gloss',9),
  (10,4,9,0,1,NULL,'en','race','race',NULL,NULL,NULL,NULL,'gloss',9);

INSERT INTO examples (id, sense_id, translation_id, section_id, ord, text, text_lang, translation, source, matched, tatoeba_id, author, tatoeba_tr_id, tr_author) VALUES
  (1,NULL,4,2,0,'He runs every morning.','en','Il court tous les matins.','tatoeba','translation',123,'alice',9123,'dora'),
  (2,7,7,3,0,'Il court vite.','fr','He runs fast.','wiktionary','translation',NULL,NULL,NULL,NULL),
  (3,NULL,NULL,2,0,'I run daily.','en','Je cours tous les jours.','tatoeba','headword',456,'bob',9456,'erin'),
  (4,NULL,NULL,1,0,'It was a long run.','en','C''était une longue course.','tatoeba','headword',789,'carol',NULL,NULL),
  (5,NULL,3,1,0,'La course a commencé.','fr','The race began.','wiktionary','translation',NULL,NULL,NULL,NULL),
  (6,3,NULL,NULL,0,'The kids run.','en',NULL,'wiktionary','sense',NULL,NULL,NULL,NULL),
  -- untranslated example hanging on a translation: hidden from bilingual()
  (7,NULL,4,2,1,'Run, Forrest!','en',NULL,'wiktionary','translation',NULL,NULL,NULL,NULL);

INSERT INTO audio (id, headword_id, ord, file, ogg, mp3, accents) VALUES
  (1,1,0,'En-us-run.ogg','c/c1/En-us-run.ogg','transcoded/c/c1/En-us-run.ogg/En-us-run.ogg.mp3','["AmE"]'),
  (2,1,1,'En-uk-run.ogg','a/a1/En-uk-run.ogg','transcoded/a/a1/En-uk-run.ogg/En-uk-run.ogg.mp3','["BrE"]'),
  (3,3,0,'LL-Q150 (fra)-Ana-course.wav','e/e6/LL-Q150_%28fra%29-Ana-course.wav','transcoded/e/e6/LL-Q150_%28fra%29-Ana-course.wav/LL-Q150_%28fra%29-Ana-course.wav.mp3','["France","Lyon"]');

INSERT INTO synonyms (section_id, sense_id, word) VALUES
  (2,3,'sprint'),(2,3,'dash'),(2,4,'dash'),(2,4,'operate');
"#;
