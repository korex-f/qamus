//! Pass 3: Tatoeba example pairs, matched to headwords and translations.
//! Streaming and memory-bounded; see CLAUDE.md ("Tatoeba") for the rules.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;

use anyhow::{Context, Result};
use qamus_core::normalize::search_key;
use rusqlite::params;

use crate::db::Db;

/// Longest sentence (in characters) accepted on either side of a pair.
pub const MAX_CHARS: usize = 200;
/// Pairs kept per translation row.
pub const CAP_TRANSLATION: usize = 2;
/// Headword-only pairs kept per headword.
pub const CAP_HEADWORD: usize = 5;
/// Preferred sentence length, in characters.
pub const PREFERRED: std::ops::RangeInclusive<usize> = 20..=90;
/// `ord` of the first Tatoeba pair on a translation (Wiktionary pairs come first).
const TRANSLATION_ORD_BASE: i64 = 10;

#[derive(Debug, Default, Clone)]
pub struct TatoebaStats {
    pub pairs_read: u64,
    /// A side is missing from the sentence files.
    pub pairs_unresolved: u64,
    /// A side is longer than [`MAX_CHARS`].
    pub pairs_too_long: u64,
    /// Pairs with at least one translation-matched attachment (either direction).
    pub pairs_translation: u64,
    /// Pairs with only headword candidates.
    pub pairs_headword_only: u64,
    pub pairs_unmatched: u64,
    pub inserted_translation: u64,
    pub inserted_headword: u64,
    /// Inserted rows whose text is English / French.
    pub inserted_en_text: u64,
    pub inserted_fr_text: u64,
    /// Document-frequency cutoff, per language of the sentences.
    pub df_en: DfStats,
    pub df_fr: DfStats,
}

/// Translation words dropped as match evidence because their headword is in
/// more than the allowed share of the linked sentences.
#[derive(Debug, Default, Clone)]
pub struct DfStats {
    /// Linked (kept) sentences of this language.
    pub sentences: u32,
    /// Largest df still accepted: a word with a higher df is excluded.
    pub limit: u32,
    /// Distinct excluded translation words written in this language.
    pub excluded: usize,
    /// The 15 excluded words with the highest df, `(word, df)`.
    pub top: Vec<(String, u32)>,
}

impl DfStats {
    fn fmt_into(&self, f: &mut std::fmt::Formatter<'_>, lang: &str) -> std::fmt::Result {
        writeln!(
            f,
            "tatoeba: df cutoff {lang}: {} linked sentences, translation words in more than {} excluded ({} words)",
            self.sentences, self.limit, self.excluded
        )?;
        if !self.top.is_empty() {
            let top: Vec<String> = self.top.iter().map(|(w, n)| format!("{w} {n}")).collect();
            writeln!(f, "tatoeba:   top excluded {lang}: {}", top.join(", "))?;
        }
        Ok(())
    }
}

impl std::fmt::Display for TatoebaStats {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        writeln!(
            f,
            "tatoeba: {} pairs read, {} unresolved, {} too long; matched: {} by translation, {} headword-only, {} none",
            self.pairs_read,
            self.pairs_unresolved,
            self.pairs_too_long,
            self.pairs_translation,
            self.pairs_headword_only,
            self.pairs_unmatched
        )?;
        writeln!(
            f,
            "tatoeba: inserted {} ({} translation, {} headword; {} English text, {} French text)",
            self.inserted_translation + self.inserted_headword,
            self.inserted_translation,
            self.inserted_headword,
            self.inserted_en_text,
            self.inserted_fr_text
        )?;
        self.df_en.fmt_into(f, "EN")?;
        self.df_fr.fmt_into(f, "FR")
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    En,
    Fr,
}

/// Lowercase, diacritics stripped ([`search_key`]), split on characters that
/// are not alphabetic, `'` or `-`; leading/trailing `'`/`-` are trimmed.
/// French also splits on elision apostrophes ("l'homme" → "l", "homme"); the
/// typographic apostrophe is treated as `'`.
pub fn tokenize(text: &str, lang: Lang) -> Vec<String> {
    let key = search_key(&text.replace('\u{2019}', "'"));
    key.split(|c: char| {
        !(c.is_alphabetic() || c == '-' || (c == '\'' && lang == Lang::En))
        // French: an apostrophe separates.
    })
    .map(|t| t.trim_matches(['\'', '-']))
    .filter(|t| !t.is_empty())
    .map(str::to_owned)
    .collect()
}

/// Lookup keys of a token list: each token, its hyphen parts, and for English
/// a possessive "'s" dropped ("runner's" → "runner"; "don't" stays whole).
fn lookup_keys(tokens: &[String], lang: Lang) -> HashSet<String> {
    let mut keys = HashSet::new();
    for t in tokens {
        keys.insert(t.clone());
        if t.contains('-') {
            keys.extend(t.split('-').filter(|p| !p.is_empty()).map(str::to_owned));
        }
        if lang == Lang::En
            && let Some(head) = t.strip_suffix("'s")
            && !head.is_empty()
        {
            keys.insert(head.to_owned());
        }
    }
    keys
}

/// Sort key of a candidate: sentences of 20-90 characters first, then
/// shorter ones, then by id for determinism.
pub fn preference(chars: usize) -> (u8, usize) {
    (u8::from(!PREFERRED.contains(&chars)), chars)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cand {
    pref: (u8, usize),
    eng: u64,
    fra: u64,
    /// Hash of the sentence shown as `text`: candidates with the same text
    /// (the tu/vous variants of one English sentence) count once.
    text: u64,
}

pub fn text_key(text: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.trim().hash(&mut h);
    h.finish()
}

impl Ord for Cand {
    fn cmp(&self, o: &Self) -> std::cmp::Ordering {
        (self.pref, self.eng, self.fra).cmp(&(o.pref, o.eng, o.fra))
    }
}
impl PartialOrd for Cand {
    fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}

/// A bounded buffer keeping the best `cap` candidates (sort on insert).
#[derive(Debug, Default)]
pub struct Best {
    cands: Vec<Cand>,
}

impl Best {
    pub fn offer(&mut self, c: Cand, cap: usize) {
        if self.cands.iter().any(|o| o.eng == c.eng && o.fra == c.fra) {
            return;
        }
        // Same text: keep only the preferred candidate.
        if let Some(i) = self.cands.iter().position(|o| o.text == c.text) {
            if c < self.cands[i] {
                self.cands.remove(i);
            } else {
                return;
            }
        }
        self.cands.push(c);
        self.cands.sort();
        self.cands.truncate(cap);
    }
}

/// What a translation word looks like in a sentence.
#[derive(Debug)]
enum Pattern {
    /// One word: matches a token equal to `norm`, or a token that is a
    /// headword or form of one of `hids`.
    Word { norm: String, hids: Vec<i64> },
    /// Several words: normalized substring on word boundaries
    /// (stored as " w1 w2 ").
    Phrase(String),
}

#[derive(Debug)]
struct Target {
    translation_id: i64,
    section_id: i64,
    pattern: Pattern,
    /// Too frequent to count as evidence (see [`Freq`]).
    excluded: bool,
}

/// Document frequencies of one language over its linked sentences: how many
/// sentences contain each headword (or form of it), counted once per sentence.
#[derive(Debug, Default)]
struct Freq {
    hid: HashMap<i64, u32>,
    /// Same for raw lookup keys, for words without a headword in the pack.
    key: HashMap<String, u32>,
    sentences: u32,
    /// A word with a higher df is too frequent to be evidence.
    limit: u32,
}

impl Freq {
    fn count<'a>(
        texts: impl Iterator<Item = &'a str>,
        lang: Lang,
        lex: &Lexicon,
        max_df: f64,
    ) -> Freq {
        let mut f = Freq::default();
        for text in texts {
            let side = Side::new(text, lang, lex);
            f.sentences += 1;
            for h in &side.hids {
                *f.hid.entry(*h).or_default() += 1;
            }
            for k in &side.keys {
                *f.key.entry(k.clone()).or_default() += 1;
            }
        }
        f.limit = (f64::from(f.sentences) * max_df).floor() as u32;
        f
    }

    /// df of one token: its most frequent headword, or the token itself when
    /// it has no headword in the lexicon.
    fn token_df(&self, token: &str, lex: &Lexicon) -> u32 {
        match lex.get(token) {
            Some(v) if !v.is_empty() => v
                .iter()
                .map(|e| self.hid.get(&e.0).copied().unwrap_or(0))
                .max()
                .unwrap_or(0),
            _ => self.key.get(token).copied().unwrap_or(0),
        }
    }

    /// df of a translation pattern. A phrase counts as frequent only when
    /// every one of its words is, so it takes the lowest word df.
    fn pattern_df(&self, p: &Pattern, lex: &Lexicon) -> u32 {
        match p {
            Pattern::Word { norm, .. } => self.token_df(norm, lex),
            Pattern::Phrase(s) => s
                .split_whitespace()
                .map(|w| self.token_df(w, lex))
                .min()
                .unwrap_or(0),
        }
    }
}

/// A sentence prepared for matching.
struct Side {
    keys: HashSet<String>,
    /// Every headword a token is the spelling or a form of.
    hids: HashSet<i64>,
    /// Like `hids`, but a token that is itself a headword spelling counts
    /// only for that headword, not for the lemmas it is merely a form of
    /// ("cours" → the noun, not courir). Used for headword-only pairs.
    strong: HashSet<i64>,
    joined: String,
}

impl Side {
    fn new(text: &str, lang: Lang, lex: &Lexicon) -> Side {
        let tokens = tokenize(text, lang);
        let keys = lookup_keys(&tokens, lang);
        let mut hids = HashSet::new();
        let mut strong = HashSet::new();
        for entries in keys.iter().filter_map(|k| lex.get(k)) {
            let any_exact = entries.iter().any(|e| e.1);
            for &(id, exact) in entries {
                hids.insert(id);
                if exact || !any_exact {
                    strong.insert(id);
                }
            }
        }
        let joined = format!(" {} ", tokens.join(" "));
        Side {
            keys,
            hids,
            strong,
            joined,
        }
    }

    fn matches(&self, p: &Pattern) -> bool {
        match p {
            Pattern::Word { norm, hids } => {
                self.keys.contains(norm) || hids.iter().any(|h| self.hids.contains(h))
            }
            Pattern::Phrase(pat) => self.joined.contains(pat.as_str()),
        }
    }
}

/// token → headword ids (headword spelling or inflected form), only for
/// headwords with at least one translation row (the stopword guard).
/// The flag is true when the token is the headword's own spelling.
type Lexicon = HashMap<String, Vec<(i64, bool)>>;

fn load_lexicon(db: &Db, lang: &str, target_lang: &str) -> Result<(Lexicon, HashSet<i64>)> {
    let with_tr: HashSet<i64> = db
        .conn
        .prepare(
            "SELECT DISTINCT s.headword_id FROM translations t \
             JOIN pos_sections s ON s.id = t.section_id WHERE t.target_lang = ?1",
        )?
        .query_map([target_lang], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    let mut lex = Lexicon::new();
    let mut add = |norm: String, id: i64, exact: bool| {
        let v = lex.entry(norm).or_default();
        if !v.iter().any(|e| e.0 == id) {
            v.push((id, exact));
        }
    };
    let mut st = db
        .conn
        .prepare("SELECT id, word_norm FROM headwords WHERE lang = ?1")?;
    for row in st.query_map([lang], |r| {
        Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
    })? {
        let (id, norm) = row?;
        if with_tr.contains(&id) {
            add(norm, id, true);
        }
    }
    let mut st = db
        .conn
        .prepare("SELECT form_norm, headword_id FROM form_index")?;
    for row in st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))? {
        let (norm, id) = row?;
        if with_tr.contains(&id) {
            add(norm, id, false);
        }
    }
    Ok((lex, with_tr))
}

/// Drop parentheticals: "(of a vessel) to sail (fast)" → "to sail".
fn strip_parens(s: &str) -> String {
    let mut out = String::new();
    let mut depth = 0usize;
    for c in s.chars() {
        match c {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    out
}

/// The matching pattern of a translation word. English: a leading "to ",
/// "a ", "an ", "the " is dropped. French: a leading reflexive "se "/"s'".
fn pattern_for(word: &str, lang: Lang, lex: &Lexicon) -> Option<Pattern> {
    let clean = strip_parens(word);
    let mut tokens = tokenize(&clean, lang);
    match lang {
        Lang::En => {
            while tokens.len() > 1 && matches!(tokens[0].as_str(), "to" | "a" | "an" | "the") {
                tokens.remove(0);
            }
        }
        Lang::Fr => {
            let reflexive = clean.trim_start().to_lowercase();
            if tokens.len() > 1
                && (reflexive.starts_with("se ")
                    || reflexive.starts_with("s'")
                    || reflexive.starts_with("s\u{2019}"))
            {
                tokens.remove(0);
            }
        }
    }
    match tokens.len() {
        0 => None,
        1 => {
            let norm = tokens.remove(0);
            let hids = lex
                .get(&norm)
                .map(|v| v.iter().map(|e| e.0).collect())
                .unwrap_or_default();
            Some(Pattern::Word { norm, hids })
        }
        _ => Some(Pattern::Phrase(format!(" {} ", tokens.join(" ")))),
    }
}

/// Per source headword: its translation targets (in section, then row order)
/// and the section that headword-only pairs attach to.
#[derive(Default)]
struct Targets {
    by_head: HashMap<i64, Vec<Target>>,
    /// Distinct translation words excluded by the df cutoff, with their df.
    excluded: HashMap<String, u32>,
}

fn pattern_id(p: &Pattern) -> &str {
    match p {
        Pattern::Word { norm, .. } => norm.as_str(),
        Pattern::Phrase(p) => p.trim(),
    }
}

impl Targets {
    fn load(
        db: &Db,
        origin_filter: &str,
        target_lang: &str,
        target: Lang,
        target_lex: &Lexicon,
        freq: &Freq,
        source_heads: &HashSet<i64>,
    ) -> Result<Targets> {
        let sql = format!(
            "SELECT s.headword_id, t.id, t.section_id, t.word FROM translations t \
             JOIN pos_sections s ON s.id = t.section_id \
             WHERE t.target_lang = ?1 AND {origin_filter} ORDER BY s.headword_id, s.ord, t.id"
        );
        let mut by_head: HashMap<i64, Vec<Target>> = HashMap::new();
        let mut excluded: HashMap<String, u32> = HashMap::new();
        let mut st = db.conn.prepare(&sql)?;
        let rows = st.query_map([target_lang], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, String>(3)?,
            ))
        })?;
        for row in rows {
            let (hid, translation_id, section_id, word) = row?;
            if !source_heads.contains(&hid) {
                continue;
            }
            if let Some(pattern) = pattern_for(&word, target, target_lex) {
                let df = freq.pattern_df(&pattern, target_lex);
                let too_frequent = df > freq.limit;
                if too_frequent {
                    excluded.insert(pattern_id(&pattern).to_owned(), df);
                }
                by_head.entry(hid).or_default().push(Target {
                    translation_id,
                    section_id,
                    pattern,
                    excluded: too_frequent,
                });
            }
        }
        Ok(Targets { by_head, excluded })
    }

    fn df_stats(&self, freq: &Freq) -> DfStats {
        let mut top: Vec<(String, u32)> =
            self.excluded.iter().map(|(w, n)| (w.clone(), *n)).collect();
        top.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let excluded = top.len();
        top.truncate(15);
        DfStats {
            sentences: freq.sentences,
            limit: freq.limit,
            excluded,
            top,
        }
    }
}

/// `id → (text, author)` of the needed sentences of one detailed export.
fn load_sentences(
    path: &Path,
    needed: &HashSet<u64>,
) -> Result<HashMap<u64, (String, Option<String>)>> {
    let file = File::open(path).with_context(|| format!("opening {}", path.display()))?;
    let mut rd = BufReader::with_capacity(1 << 20, file);
    let mut out = HashMap::with_capacity(needed.len());
    let mut buf = Vec::new();
    loop {
        buf.clear();
        if rd.read_until(b'\n', &mut buf)? == 0 {
            break;
        }
        let Ok(line) = std::str::from_utf8(&buf) else {
            continue;
        };
        let mut f = line.trim_end_matches(['\n', '\r']).splitn(6, '\t');
        let (Some(id), Some(_lang), Some(text)) = (f.next(), f.next(), f.next()) else {
            continue;
        };
        let Ok(id) = id.parse::<u64>() else { continue };
        if !needed.contains(&id) || text.trim().is_empty() {
            continue;
        }
        let author = f
            .next()
            .map(str::trim)
            .filter(|a| !a.is_empty() && *a != "\\N")
            .map(str::to_owned);
        out.insert(id, (text.trim().to_owned(), author));
    }
    Ok(out)
}

fn load_links(path: &Path) -> Result<Vec<(u64, u64)>> {
    let file = File::open(path).with_context(|| format!("opening {}", path.display()))?;
    let mut out = Vec::new();
    for line in BufReader::new(file).split(b'\n') {
        let line = line?;
        let Ok(line) = std::str::from_utf8(&line) else {
            continue;
        };
        let mut f = line.trim_end_matches('\r').split('\t');
        if let (Some(Ok(e)), Some(Ok(fr))) = (
            f.next().map(str::parse::<u64>),
            f.next().map(str::parse::<u64>),
        ) {
            out.push((e, fr));
        }
    }
    Ok(out)
}

/// `(direction, kind, id)`: direction 0 = EN→FR (text is English), 1 = FR→EN;
/// kind 0 = translation row, 1 = headword; id = translation or headword id.
type Key = (u8, u8, i64);

#[derive(Default)]
struct Bucket {
    section_id: i64,
    best: Best,
}

/// Offer `cand` for every target of `head` matched by `other`; headword-only
/// otherwise. Returns `(translation_matched, headword_only)`.
#[allow(clippy::too_many_arguments)]
fn attach(
    buckets: &mut HashMap<Key, Bucket>,
    dir: u8,
    head: i64,
    head_is_strong: bool,
    targets: &[Target],
    other: &Side,
    cand: &Cand,
) -> (bool, bool) {
    let mut seen_norms: Vec<&str> = Vec::new();
    let mut matched = false;
    for t in targets {
        if t.excluded || !other.matches(&t.pattern) {
            continue;
        }
        // One row per distinct translation word and pair.
        let id = pattern_id(&t.pattern);
        if seen_norms.contains(&id) {
            continue;
        }
        seen_norms.push(id);
        matched = true;
        let b = buckets.entry((dir, 0, t.translation_id)).or_default();
        b.section_id = t.section_id;
        b.best.offer(cand.clone(), CAP_TRANSLATION);
    }
    if matched || !head_is_strong {
        return (matched, false);
    }
    let Some(first) = targets.first() else {
        return (false, false);
    };
    let b = buckets.entry((dir, 1, head)).or_default();
    b.section_id = first.section_id;
    b.best.offer(cand.clone(), CAP_HEADWORD);
    (false, true)
}

/// Run the pass: read the three TSVs from `dir` and insert the pairs.
pub fn run(db: &Db, dir: &Path, max_df: f64) -> Result<TatoebaStats> {
    let mut stats = TatoebaStats::default();
    let links = load_links(&dir.join("eng-fra_links.tsv"))?;
    stats.pairs_read = links.len() as u64;
    let need_eng: HashSet<u64> = links.iter().map(|l| l.0).collect();
    let need_fra: HashSet<u64> = links.iter().map(|l| l.1).collect();
    let eng = load_sentences(&dir.join("eng_sentences_detailed.tsv"), &need_eng)?;
    let fra = load_sentences(&dir.join("fra_sentences_detailed.tsv"), &need_fra)?;
    drop((need_eng, need_fra));

    let (en_lex, en_heads) = load_lexicon(db, "en", "fr")?;
    let (fr_lex, fr_heads) = load_lexicon(db, "fr", "en")?;

    // Keep the usable pairs, then count document frequencies over the
    // distinct sentences they link.
    let mut kept: Vec<(u64, u64)> = Vec::with_capacity(links.len());
    for (eid, fid) in links {
        let (Some(e), Some(f)) = (eng.get(&eid), fra.get(&fid)) else {
            stats.pairs_unresolved += 1;
            continue;
        };
        if e.0.chars().count() > MAX_CHARS || f.0.chars().count() > MAX_CHARS {
            stats.pairs_too_long += 1;
            continue;
        }
        kept.push((eid, fid));
    }
    let kept_en: HashSet<u64> = kept.iter().map(|p| p.0).collect();
    let kept_fr: HashSet<u64> = kept.iter().map(|p| p.1).collect();
    let en_freq = Freq::count(
        kept_en.iter().map(|id| eng[id].0.as_str()),
        Lang::En,
        &en_lex,
        max_df,
    );
    let fr_freq = Freq::count(
        kept_fr.iter().map(|id| fra[id].0.as_str()),
        Lang::Fr,
        &fr_lex,
        max_df,
    );
    drop((kept_en, kept_fr));

    // English headwords' French translation words are judged by French df.
    let en_targets = Targets::load(db, "1", "fr", Lang::Fr, &fr_lex, &fr_freq, &en_heads)?;
    let fr_targets = Targets::load(
        db,
        "t.origin = 'gloss'",
        "en",
        Lang::En,
        &en_lex,
        &en_freq,
        &fr_heads,
    )?;
    stats.df_fr = en_targets.df_stats(&fr_freq);
    stats.df_en = fr_targets.df_stats(&en_freq);

    let mut buckets: HashMap<Key, Bucket> = HashMap::new();
    for (eid, fid) in kept {
        let (e, f) = (&eng[&eid], &fra[&fid]);
        let (elen, flen) = (e.0.chars().count(), f.0.chars().count());
        let es = Side::new(&e.0, Lang::En, &en_lex);
        let fs = Side::new(&f.0, Lang::Fr, &fr_lex);
        let (mut any_tr, mut any_hw) = (false, false);
        let en_cand = Cand {
            pref: preference(elen),
            eng: eid,
            fra: fid,
            text: text_key(&e.0),
        };
        for h in &es.hids {
            if let Some(ts) = en_targets.by_head.get(h) {
                let (t, hw) = attach(
                    &mut buckets,
                    0,
                    *h,
                    es.strong.contains(h),
                    ts,
                    &fs,
                    &en_cand,
                );
                any_tr |= t;
                any_hw |= hw;
            }
        }
        let fr_cand = Cand {
            pref: preference(flen),
            text: text_key(&f.0),
            ..en_cand
        };
        for h in &fs.hids {
            if let Some(ts) = fr_targets.by_head.get(h) {
                let (t, hw) = attach(
                    &mut buckets,
                    1,
                    *h,
                    fs.strong.contains(h),
                    ts,
                    &es,
                    &fr_cand,
                );
                any_tr |= t;
                any_hw |= hw;
            }
        }
        if any_tr {
            stats.pairs_translation += 1;
        } else if any_hw {
            stats.pairs_headword_only += 1;
        } else {
            stats.pairs_unmatched += 1;
        }
    }

    let mut keys: Vec<Key> = buckets.keys().copied().collect();
    keys.sort_unstable();
    let mut ins = db.conn.prepare(
        "INSERT INTO examples (sense_id, translation_id, section_id, ord, text, text_lang, translation, \
         source, matched, tatoeba_id, author, tatoeba_tr_id, tr_author) \
         VALUES (NULL,?1,?2,?3,?4,?5,?6,'tatoeba',?7,?8,?9,?10,?11)",
    )?;
    for key in keys {
        let (dir_, kind, id) = key;
        let b = &buckets[&key];
        for (i, c) in b.best.cands.iter().enumerate() {
            let (e, f) = (&eng[&c.eng], &fra[&c.fra]);
            // EN→FR: text is English; FR→EN: text is French.
            let (text, tr, lang, tid, tauthor_id) = if dir_ == 0 {
                (e, f, "en", c.eng, c.fra)
            } else {
                (f, e, "fr", c.fra, c.eng)
            };
            let (translation_id, matched, ord) = if kind == 0 {
                (Some(id), "translation", TRANSLATION_ORD_BASE + i as i64)
            } else {
                (None, "headword", i as i64)
            };
            ins.execute(params![
                translation_id,
                b.section_id,
                ord,
                text.0,
                lang,
                tr.0,
                matched,
                tid as i64,
                text.1,
                tauthor_id as i64,
                tr.1
            ])?;
            if kind == 0 {
                stats.inserted_translation += 1;
            } else {
                stats.inserted_headword += 1;
            }
            if dir_ == 0 {
                stats.inserted_en_text += 1;
            } else {
                stats.inserted_fr_text += 1;
            }
        }
    }
    Ok(stats)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: &str, l: Lang) -> Vec<String> {
        tokenize(s, l)
    }

    #[test]
    fn tokenizer_splits_and_normalizes() {
        assert_eq!(
            t("I'm running, aren't I? Well-known!", Lang::En),
            ["i'm", "running", "aren't", "i", "well-known"]
        );
        assert_eq!(t("  Café  CRÈME ", Lang::Fr), ["cafe", "creme"]);
        assert_eq!(t("'quoted' -dash-", Lang::En), ["quoted", "dash"]);
        assert_eq!(t("12 + 3 = ?", Lang::En), Vec::<String>::new());
    }

    #[test]
    fn tokenizer_splits_french_elision() {
        assert_eq!(t("l'homme", Lang::Fr), ["l", "homme"]);
        assert_eq!(
            t("Qu\u{2019}est-ce que j'ai?", Lang::Fr),
            ["qu", "est-ce", "que", "j", "ai"]
        );
        assert_eq!(t("peut-être", Lang::Fr), ["peut-etre"]);
        // English keeps the apostrophe (and looks up a possessive without its 's).
        assert_eq!(t("John's house", Lang::En), ["john's", "house"]);
        let keys = lookup_keys(&t("John's peut-etre don't", Lang::En), Lang::En);
        assert!(keys.contains("john") && keys.contains("peut") && keys.contains("etre"));
        assert!(keys.contains("don't") && !keys.contains("don"));
    }

    #[test]
    fn preference_orders_20_to_90_first_then_shorter() {
        let mut v = [150usize, 5, 90, 20, 91, 19, 40];
        v.sort_by_key(|&n| preference(n));
        assert_eq!(v, [20, 40, 90, 5, 19, 91, 150]);
    }

    #[test]
    fn best_buffer_keeps_the_best_and_dedupes() {
        let c = |len: usize, e: u64| Cand {
            pref: preference(len),
            eng: e,
            fra: e,
            text: e,
        };
        let mut b = Best::default();
        for (len, e) in [(150, 1), (30, 2), (10, 3), (30, 2), (60, 4)] {
            b.offer(c(len, e), 2);
        }
        let ids: Vec<u64> = b.cands.iter().map(|c| c.eng).collect();
        assert_eq!(ids, [2, 4]);
    }

    #[test]
    fn best_buffer_dedupes_by_text_keeping_the_preferred() {
        let c = |len: usize, eng: u64, fra: u64, text: &str| Cand {
            pref: preference(len),
            eng,
            fra,
            text: text_key(text),
        };
        let mut b = Best::default();
        // Two French variants (tu/vous) of one English sentence, and another sentence.
        b.offer(c(24, 9, 91, "You've run out of time."), 5);
        b.offer(c(24, 9, 90, "You've run out of time."), 5);
        b.offer(c(30, 4, 40, "Time is up."), 5);
        let ids: Vec<(u64, u64)> = b.cands.iter().map(|c| (c.eng, c.fra)).collect();
        assert_eq!(ids, [(9, 90), (4, 40)]);
    }

    #[test]
    fn a_headword_spelling_does_not_attach_to_the_lemma_it_is_a_form_of() {
        // "cours" is the noun (id 2) and also a form of courir (id 1).
        let lex = Lexicon::from([
            ("courir".to_owned(), vec![(1, true)]),
            ("cours".to_owned(), vec![(2, true), (1, false)]),
            ("court".to_owned(), vec![(1, false)]),
        ]);
        let s = Side::new("Le cours court.", Lang::Fr, &lex);
        assert!(s.hids.contains(&1) && s.hids.contains(&2));
        assert!(s.strong.contains(&2));
        // "court" is only a form of courir: strong for it.
        assert!(s.strong.contains(&1));
        let s = Side::new("Le cours.", Lang::Fr, &lex);
        assert!(s.hids.contains(&1) && !s.strong.contains(&1));
    }

    #[test]
    fn patterns_strip_markers_and_match_on_word_boundaries() {
        let lex = Lexicon::from([("run".to_owned(), vec![(7, true)])]);
        let side = |s: &str, l| Side::new(s, l, &lex);
        let p = pattern_for("to run", Lang::En, &lex).unwrap();
        assert!(matches!(&p, Pattern::Word { norm, hids } if norm == "run" && hids == &[7]));
        // "ran" is a form of run (headword 7) in the lexicon below.
        let mut lex2 = lex.clone();
        lex2.insert("ran".into(), vec![(7, false)]);
        assert!(Side::new("He ran home.", Lang::En, &lex2).matches(&p));
        assert!(
            side("He runs home.", Lang::En).matches(&pattern_for("runs", Lang::En, &lex).unwrap())
        );
        let ph = pattern_for("bring up (a child)", Lang::En, &lex).unwrap();
        assert!(side("They bring up kids.", Lang::En).matches(&ph));
        assert!(!side("They bring upper kids.", Lang::En).matches(&ph));
        let se = pattern_for("se passer", Lang::Fr, &lex).unwrap();
        assert!(matches!(&se, Pattern::Word { norm, .. } if norm == "passer"));
        assert!(pattern_for("(of a vessel)", Lang::En, &lex).is_none());
    }

    #[test]
    fn document_frequency_cutoff_excludes_frequent_words() {
        // "de" (1) in 6 of 10 sentences, "chat" (2) in 1, "etre" (3) via the form "est" in 5.
        let lex = Lexicon::from([
            ("de".to_owned(), vec![(1, true)]),
            ("chat".to_owned(), vec![(2, true)]),
            ("etre".to_owned(), vec![(3, true)]),
            ("est".to_owned(), vec![(3, false)]),
        ]);
        let texts = [
            "Le chat de Paul.",
            "De rien, de rien, de rien.",
            "Il est de Lyon.",
            "Elle est de Nice.",
            "Il est la.",
            "Elle est ici.",
            "Il est la, de nouveau.",
            "Bonjour.",
            "Salut.",
            "Merci beaucoup.",
        ];
        // 30% of 10 sentences: a word in more than 3 is too frequent.
        let f = Freq::count(texts.iter().copied(), Lang::Fr, &lex, 0.3);
        assert_eq!((f.sentences, f.limit), (10, 3));
        // Counted once per sentence, forms count for their headword.
        assert_eq!(f.hid[&1], 5);
        assert_eq!(f.hid[&2], 1);
        assert_eq!(f.hid[&3], 5);
        // Words without a headword fall back to the token itself.
        assert_eq!(f.key["bonjour"], 1);
        let df = |w: &str| f.pattern_df(&pattern_for(w, Lang::Fr, &lex).unwrap(), &lex);
        assert!(df("de") > f.limit && df("etre") > f.limit);
        assert!(df("chat") <= f.limit && df("bonjour") <= f.limit);
        // A phrase is excluded only when every word is frequent.
        assert!(df("de etre") > f.limit);
        assert!(df("de chat") <= f.limit);
        // The cutoff off (1.0) excludes nothing.
        let all = Freq::count(texts.iter().copied(), Lang::Fr, &lex, 1.0);
        assert!(all.pattern_df(&pattern_for("de", Lang::Fr, &lex).unwrap(), &lex) <= all.limit);
    }

    #[test]
    fn excluded_targets_fall_back_to_headword_only() {
        let lex = Lexicon::from([("de".to_owned(), vec![(1, true)])]);
        let pattern = pattern_for("de", Lang::Fr, &lex).unwrap();
        let ts = [Target {
            translation_id: 5,
            section_id: 9,
            pattern,
            excluded: true,
        }];
        let other = Side::new("Je suis fou de vous.", Lang::Fr, &lex);
        let cand = Cand {
            pref: preference(30),
            eng: 1,
            fra: 2,
            text: 0,
        };
        let mut buckets = HashMap::new();
        let r = attach(&mut buckets, 0, 7, true, &ts, &other, &cand);
        assert_eq!(r, (false, true));
        assert!(buckets.contains_key(&(0, 1, 7)) && !buckets.contains_key(&(0, 0, 5)));
        // Not excluded: the same pair attaches to the translation.
        let ts = [Target {
            excluded: false,
            ..ts.into_iter().next().unwrap()
        }];
        let mut buckets = HashMap::new();
        assert_eq!(
            attach(&mut buckets, 0, 7, true, &ts, &other, &cand),
            (true, false)
        );
    }
}
