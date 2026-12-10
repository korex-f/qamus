//! The facade every front-end calls: query normalization, cache, sources.

use crate::Error;
use crate::cache::{Cache, Ttl, now_unix};
use crate::entry::{
    BilingualEntry, Card, CardSense, DefinitionEntry, DefinitionSection, DefinitionSense,
    ExamplePair, ExampleSource, Matched, Overview, SuggestMatch, Suggestion,
};
use crate::model::{
    Entry, JSON_SCHEMA_VERSION, LangCode, LanguageSection, LookupResult, MatchKind, Provenance,
    Sense, lang_name,
};
use crate::normalize::{clean_query, strip_diacritics};
use crate::pack::MAX_SUGGEST;
use crate::pack::Pack;
use crate::source::{Source, SourceError, SourceKind};

#[derive(Debug, Clone, Default)]
pub struct LookupOptions {
    /// Languages to return, in output order; empty = every language found.
    pub langs: Vec<LangCode>,
    /// Bypass fresh cache entries and refetch.
    pub refresh: bool,
}

pub struct Dictionary {
    cache: Cache,
    sources: Vec<Box<dyn Source>>,
    packs: Vec<Pack>,
    ttl: Ttl,
    clock: fn() -> i64,
    refresh: bool,
    offline: bool,
}

/// Shown by [`Dictionary::overview`] when it falls back to REST because no
/// pack is installed.
pub const NO_PACK_NOTICE: &str =
    "No offline data installed: run `qamus data install en-fr` for translations";

/// Cards: first N senses in the REST fallback overview.
const REST_CARD_SENSES: usize = 2;

/// Title variants to try, most specific first, without duplicates:
/// exact, lowercased, then lowercased with diacritics stripped.
pub fn candidates(query: &str) -> Vec<(String, MatchKind)> {
    let exact = clean_query(query);
    let lower = exact.to_lowercase();
    let stripped = strip_diacritics(&lower);
    let mut out: Vec<(String, MatchKind)> = Vec::new();
    let mut push = |s: String, k: MatchKind| {
        if !s.is_empty() && !out.iter().any(|(t, _)| *t == s) {
            out.push((s, k));
        }
    };
    push(exact, MatchKind::Exact);
    push(lower, MatchKind::Lowercased);
    push(stripped, MatchKind::DiacriticsStripped);
    out
}

struct Hit<T> {
    data: T,
    cached: bool,
    stale: bool,
    fetched_at: i64,
}

impl Dictionary {
    pub fn new(cache: Cache, sources: Vec<Box<dyn Source>>) -> Self {
        Self {
            cache,
            sources,
            packs: Vec::new(),
            ttl: Ttl::default(),
            clock: now_unix,
            refresh: false,
            offline: false,
        }
    }

    /// Bypass fresh REST cache entries (packs are unaffected).
    pub fn with_refresh(mut self, refresh: bool) -> Self {
        self.refresh = refresh;
        self
    }

    /// Never use the REST source: lookups read the packs only, and a word no
    /// pack has is "not found". With no pack installed, `overview` and
    /// `definition` fail with [`Error::NoPack`] (like `bilingual`).
    pub fn offline(mut self, offline: bool) -> Self {
        self.offline = offline;
        self
    }

    /// Attach installed data packs; they serve [`overview`](Self::overview),
    /// [`bilingual`](Self::bilingual) and [`definition`](Self::definition).
    pub fn with_packs(mut self, packs: Vec<Pack>) -> Self {
        self.packs = packs;
        self
    }

    pub fn packs(&self) -> &[Pack] {
        &self.packs
    }

    pub fn with_ttl(mut self, ttl: Ttl) -> Self {
        self.ttl = ttl;
        self
    }

    /// Override the clock (tests).
    pub fn with_clock(mut self, clock: fn() -> i64) -> Self {
        self.clock = clock;
        self
    }

    pub fn cache(&self) -> &Cache {
        &self.cache
    }

    pub fn cache_mut(&mut self) -> &mut Cache {
        &mut self.cache
    }

    pub fn ttl(&self) -> &Ttl {
        &self.ttl
    }

    /// Spotlight-like overview of `query`: cards for every language the word
    /// exists in (`lang` restricts the source language). With no pack, or no
    /// pack hit, a single Definition card from the REST source is returned
    /// (with a [`NO_PACK_NOTICE`] when no pack is installed at all).
    /// `Ok(None)`: nothing found anywhere.
    pub fn overview(
        &mut self,
        query: &str,
        lang: Option<&LangCode>,
    ) -> Result<Option<Overview>, Error> {
        if self.offline {
            self.require_packs()?;
        }
        let mut targets: Vec<LangCode> = Vec::new();
        for pack in &self.packs {
            for l in pack.languages()? {
                if !targets.contains(&l.code) {
                    targets.push(l.code);
                }
            }
        }
        let mut cards: Vec<Card> = Vec::new();
        let mut more: Vec<String> = Vec::new();
        for pack in &self.packs {
            let hits = pack.find(query, lang)?;
            if hits.is_empty() {
                continue;
            }
            let ov = pack.overview(&hits, query, &targets)?;
            cards.extend(ov.cards);
            for m in ov.more {
                if !more.contains(&m) {
                    more.push(m);
                }
            }
        }
        if !cards.is_empty() {
            return Ok(Some(Overview {
                schema: JSON_SCHEMA_VERSION,
                query: query.to_owned(),
                cards,
                more,
                notice: None,
            }));
        }
        let Some(def) = self.rest_definition(query, lang)? else {
            return Ok(None);
        };
        let senses: Vec<CardSense> = def
            .sections
            .iter()
            .flat_map(|s| {
                s.senses.iter().map(|x| CardSense {
                    pos_label: s.pos_label.clone(),
                    gloss: x.gloss.clone(),
                    labels: x.labels.clone(),
                })
            })
            .take(REST_CARD_SENSES)
            .collect();
        Ok(Some(Overview {
            schema: JSON_SCHEMA_VERSION,
            query: query.to_owned(),
            cards: vec![Card::Definition {
                lang: def.lang,
                headword: def.headword,
                pronunciations: Vec::new(),
                audio: Vec::new(),
                senses,
            }],
            more: vec!["--def".to_owned()],
            notice: self.packs.is_empty().then(|| NO_PACK_NOTICE.to_owned()),
        }))
    }

    /// Oxford-Hachette-style entry towards `target`. The source language is
    /// found by trying every pack (or fixed with `lang`); a headword in
    /// another language than `target` is preferred. `Ok(None)`: nothing
    /// translatable. [`Error::NoPack`] when no pack is installed.
    pub fn bilingual(
        &self,
        query: &str,
        target: &LangCode,
        lang: Option<&LangCode>,
    ) -> Result<Option<BilingualEntry>, Error> {
        self.require_packs()?;
        for pack in &self.packs {
            for hit in pack.find(query, lang)? {
                if hit.lang == *target {
                    continue;
                }
                if let Some(mut entry) = pack.bilingual(&hit, target)? {
                    entry.query = query.to_owned();
                    return Ok(Some(entry));
                }
            }
        }
        Ok(None)
    }

    /// Monolingual entry: the packs first, optionally restricted to `lang`,
    /// then the REST source when no pack has the word (or none is installed).
    pub fn definition(
        &mut self,
        query: &str,
        lang: Option<LangCode>,
    ) -> Result<Option<DefinitionEntry>, Error> {
        if self.offline {
            self.require_packs()?;
        }
        for pack in &self.packs {
            if let Some(hit) = pack.find(query, lang.as_ref())?.into_iter().next() {
                let mut entry = pack.definition(&hit)?;
                entry.query = query.to_owned();
                return Ok(Some(entry));
            }
        }
        self.rest_definition(query, lang.as_ref())
    }

    /// REST lookup converted to a [`DefinitionEntry`] (first language found,
    /// or `lang`).
    fn rest_definition(
        &mut self,
        query: &str,
        lang: Option<&LangCode>,
    ) -> Result<Option<DefinitionEntry>, Error> {
        if self.offline {
            return Ok(None);
        }
        let opts = LookupOptions {
            langs: lang.cloned().into_iter().collect(),
            refresh: self.refresh,
        };
        Ok(self
            .lookup(query, &opts)?
            .and_then(|res| definition_from_rest(res, lang)))
    }

    /// Prefix suggestions across the installed packs (see
    /// [`Pack::suggest`]): exact headwords, then lemmas of an inflected form,
    /// then prefix matches, each ranked by popularity (see
    /// [`Pack::suggest`]); when all are empty, [`Dictionary::fuzzy`] results. `limit` is clamped to 1..=50.
    /// [`Error::NoPack`] when no pack is installed.
    pub fn suggest(
        &self,
        prefix: &str,
        lang: Option<&LangCode>,
        limit: usize,
    ) -> Result<Vec<Suggestion>, Error> {
        self.require_packs()?;
        let limit = limit.clamp(1, MAX_SUGGEST);
        let mut all: Vec<Suggestion> = Vec::new();
        for pack in &self.packs {
            all.extend(pack.suggest(prefix, lang, limit)?);
        }
        // One pack keeps its own popularity order; several are merged by
        // tier (stable, so each pack's order survives within a tier).
        if self.packs.len() > 1 {
            all.sort_by_key(|s| match s.matched {
                SuggestMatch::Exact => 0,
                SuggestMatch::Inflection => 1,
                SuggestMatch::Prefix => 2,
                SuggestMatch::Fuzzy => 3,
            });
        }
        let mut out: Vec<Suggestion> = Vec::new();
        for s in all {
            if !out.iter().any(|o| o.word == s.word && o.lang == s.lang) {
                out.push(s);
            }
        }
        out.truncate(limit);
        // Nothing completes the prefix: offer close spellings instead.
        if out.is_empty() {
            return self.fuzzy(prefix, lang, limit);
        }
        Ok(out)
    }

    /// Closest spellings to `query` across the installed packs (see
    /// [`Pack::fuzzy`]), nearest first. Keys shorter than 3 characters give
    /// none. `limit` is clamped to 1..=50. [`Error::NoPack`] when no pack is
    /// installed.
    pub fn fuzzy(
        &self,
        query: &str,
        lang: Option<&LangCode>,
        limit: usize,
    ) -> Result<Vec<Suggestion>, Error> {
        self.require_packs()?;
        let limit = limit.clamp(1, MAX_SUGGEST);
        let mut all: Vec<Suggestion> = Vec::new();
        for pack in &self.packs {
            for s in pack.fuzzy(query, lang, limit)? {
                if !all.iter().any(|o| o.word == s.word && o.lang == s.lang) {
                    all.push(s);
                }
            }
        }
        // Several packs keep each pack's order, one after the other.
        all.truncate(limit);
        Ok(all)
    }

    /// The recording to play for `query`: the first pack hit that has any,
    /// preferring `accent` (case-insensitive), else BrE, else the first.
    /// `Ok(None)`: no pack has the word, or none of its hits has a recording.
    /// [`Error::NoPack`] when no pack is installed. See
    /// [`Dictionary::fetch_audio`] to get the file.
    pub fn audio(
        &self,
        query: &str,
        lang: Option<&LangCode>,
        accent: Option<&str>,
    ) -> Result<Option<crate::audio::Chosen>, Error> {
        self.require_packs()?;
        for pack in &self.packs {
            for hit in pack.find(query, lang)? {
                let list = pack.audio(hit.headword_id)?;
                if let Some(a) = crate::audio::choose(&list, accent) {
                    return Ok(Some((hit.word, hit.lang, a)));
                }
            }
        }
        Ok(None)
    }

    /// Whether any installed pack has `query` (optionally in `lang`). Packs
    /// only; [`Error::NoPack`] when none is installed.
    pub fn in_packs(&self, query: &str, lang: Option<&LangCode>) -> Result<bool, Error> {
        self.require_packs()?;
        for pack in &self.packs {
            if !pack.find(query, lang)?.is_empty() {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Download (or reuse the cached copy of) a recording; offline mode
    /// ([`Dictionary::offline`]) serves the cache only.
    pub fn fetch_audio(
        &self,
        audio: &crate::entry::Audio,
        format: crate::audio::Format,
    ) -> Result<std::path::PathBuf, Error> {
        crate::audio::fetch(audio, format, self.refresh, self.offline)
    }

    fn require_packs(&self) -> Result<(), Error> {
        if self.packs.is_empty() {
            Err(Error::NoPack)
        } else {
            Ok(())
        }
    }

    /// Look up definitions through the online sources (the REST fallback
    /// path). `Ok(None)`: no entry in the requested languages.
    pub fn lookup(
        &mut self,
        query: &str,
        opts: &LookupOptions,
    ) -> Result<Option<LookupResult>, Error> {
        let now = (self.clock)();
        let mut last_err: Option<SourceError> = None;

        for (title, match_kind) in candidates(query) {
            for source in &self.sources {
                let hit = fetch(
                    &mut self.cache,
                    &self.ttl,
                    source.as_ref(),
                    &title,
                    opts.refresh,
                    now,
                );
                let hit = match hit {
                    Ok(Some(h)) => h,
                    Ok(None) => continue,
                    Err(Error::Source(e)) => {
                        last_err = Some(e);
                        continue;
                    }
                    Err(e) => return Err(e),
                };
                let languages = sections(hit.data, &opts.langs);
                if languages.is_empty() {
                    continue;
                }
                return Ok(Some(LookupResult {
                    schema: JSON_SCHEMA_VERSION,
                    found: true,
                    query: query.to_owned(),
                    resolved: title,
                    match_kind,
                    provenance: Provenance {
                        source: source.id().to_owned(),
                        cached: hit.cached,
                        stale: hit.stale,
                        fetched_at: hit.fetched_at,
                    },
                    languages,
                }));
            }
        }
        match last_err {
            Some(e) => Err(e.into()),
            None => Ok(None),
        }
    }
}

/// Convert a REST result to a [`DefinitionEntry`] for one language section.
fn definition_from_rest(res: LookupResult, lang: Option<&LangCode>) -> Option<DefinitionEntry> {
    let section = res
        .languages
        .into_iter()
        .find(|l| lang.is_none_or(|c| *c == l.code))?;
    let sections = section
        .entries
        .into_iter()
        .map(|e| DefinitionSection {
            pos: e.pos,
            pos_label: e.pos_label.to_lowercase(),
            forms: Vec::new(),
            senses: e.senses.into_iter().map(rest_sense).collect(),
            synonyms: Vec::new(),
        })
        .collect();
    Some(DefinitionEntry {
        schema: JSON_SCHEMA_VERSION,
        query: res.query,
        headword: res.resolved,
        lang: section.code,
        match_kind: res.match_kind,
        audio: Vec::new(),
        pronunciations: Vec::new(),
        sections,
        source: "wiktionary".to_owned(),
        pack: None,
        provenance: Some(res.provenance),
    })
}

fn rest_sense(s: Sense) -> DefinitionSense {
    DefinitionSense {
        gloss: s.gloss,
        labels: s.tags,
        domains: Vec::new(),
        qualifier: None,
        examples: s
            .examples
            .into_iter()
            .map(|e| ExamplePair {
                text: e.text,
                translation: e.translation,
                source: ExampleSource::Wiktionary,
                matched: Matched::Sense,
                author: None,
                tatoeba_id: None,
                translation_author: None,
                tatoeba_translation_id: None,
            })
            .collect(),
        subsenses: s.subsenses.into_iter().map(rest_sense).collect(),
    }
}

/// Cache-first fetch of one title from one source. `Ok(None)` = not found.
fn fetch(
    cache: &mut Cache,
    ttl: &Ttl,
    source: &dyn Source,
    title: &str,
    refresh: bool,
    now: i64,
) -> Result<Option<Hit<Vec<Entry>>>, Error> {
    if source.kind() == SourceKind::Offline {
        // Offline data is authoritative and local: no TTL bookkeeping.
        return Ok(source.lookup(title)?.map(|data| Hit {
            data,
            cached: true,
            stale: false,
            fetched_at: now,
        }));
    }

    let id = source.cache_key();
    let id = id.as_str();
    let status = cache.status(id, title)?;
    if let Some(st) = status
        && !refresh
        && ttl.is_fresh(&st, now)
    {
        return Ok(if st.found {
            Some(Hit {
                data: cache.entries(id, title)?,
                cached: true,
                stale: false,
                fetched_at: st.fetched_at,
            })
        } else {
            None
        });
    }

    match source.lookup(title) {
        Ok(Some(data)) => {
            cache.store_found(id, title, &data, now)?;
            Ok(Some(Hit {
                data,
                cached: false,
                stale: false,
                fetched_at: now,
            }))
        }
        Ok(None) => {
            cache.store_not_found(id, title, now)?;
            Ok(None)
        }
        Err(e) if e.is_transient() => match status {
            // Unreachable: serve whatever we had, flagged stale.
            Some(st) if st.found => Ok(Some(Hit {
                data: cache.entries(id, title)?,
                cached: true,
                stale: true,
                fetched_at: st.fetched_at,
            })),
            Some(_) => Ok(None),
            None => Err(e.into()),
        },
        Err(e) => Err(e.into()),
    }
}

/// Group entries by language. With `langs` given: those languages, in that
/// order. Empty: every language present, in order of first appearance.
fn sections(entries: Vec<Entry>, langs: &[LangCode]) -> Vec<LanguageSection> {
    let mut order: Vec<LangCode> = Vec::new();
    if langs.is_empty() {
        for e in &entries {
            if !order.contains(&e.lang) {
                order.push(e.lang.clone());
            }
        }
    } else {
        for l in langs {
            if !order.contains(l) {
                order.push(l.clone());
            }
        }
    }
    order
        .into_iter()
        .filter_map(|code| {
            let entries: Vec<Entry> = entries.iter().filter(|e| e.lang == code).cloned().collect();
            (!entries.is_empty()).then(|| LanguageSection {
                name: lang_name(&code).unwrap_or(code.as_str()).to_owned(),
                code,
                entries,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::Mutex;

    use super::*;
    use crate::model::Sense;

    /// Scriptable source: title → entries; records calls; can be "offline".
    #[derive(Default)]
    struct Mock {
        pages: HashMap<String, Vec<Entry>>,
        offline: bool,
        calls: Mutex<Vec<String>>,
    }

    impl Source for Mock {
        fn id(&self) -> &'static str {
            "mock"
        }
        fn kind(&self) -> SourceKind {
            SourceKind::Online
        }
        fn lookup(&self, title: &str) -> Result<Option<Vec<Entry>>, SourceError> {
            self.calls.lock().unwrap().push(title.to_owned());
            if self.offline {
                return Err(SourceError::Offline {
                    host: "mock".into(),
                    reason: "test".into(),
                });
            }
            Ok(self.pages.get(title).cloned())
        }
    }

    fn code(c: &str) -> LangCode {
        c.parse().unwrap()
    }

    fn entry(word: &str, lang: &str, gloss: &str) -> Entry {
        Entry {
            word: word.into(),
            lang: code(lang),
            pos: "noun".into(),
            pos_label: "Noun".into(),
            senses: vec![Sense {
                gloss: gloss.into(),
                ..Sense::default()
            }],
        }
    }

    fn dict(mock: Mock) -> Dictionary {
        Dictionary::new(Cache::open_in_memory().unwrap(), vec![Box::new(mock)])
            .with_clock(|| 1_000_000)
    }

    #[test]
    fn candidates_order_and_dedup() {
        assert_eq!(
            candidates("Élève"),
            vec![
                ("Élève".into(), MatchKind::Exact),
                ("élève".into(), MatchKind::Lowercased),
                ("eleve".into(), MatchKind::DiacriticsStripped),
            ]
        );
        assert_eq!(
            candidates("Maison"),
            vec![
                ("Maison".into(), MatchKind::Exact),
                ("maison".into(), MatchKind::Lowercased)
            ]
        );
        assert_eq!(candidates("run").len(), 1);
        assert_eq!(candidates("  ice   cream ")[0].0, "ice cream");
    }

    #[test]
    fn accented_query_falls_back_to_stripped_title() {
        let mut m = Mock::default();
        m.pages
            .insert("eleve".into(), vec![entry("eleve", "fr", "pupil")]);
        let mut d = dict(m);
        let r = d
            .lookup("Élève", &LookupOptions::default())
            .unwrap()
            .unwrap();
        assert_eq!(r.resolved, "eleve");
        assert_eq!(r.match_kind, MatchKind::DiacriticsStripped);
        assert!(!r.provenance.cached);
        assert_eq!(r.languages[0].code, code("fr"));
        assert_eq!(r.languages[0].name, "French");

        // Second time: both the negative and positive results are cached.
        let r = d
            .lookup("Élève", &LookupOptions::default())
            .unwrap()
            .unwrap();
        assert!(r.provenance.cached);
    }

    #[test]
    fn filters_languages_and_reports_missing() {
        let mut m = Mock::default();
        m.pages
            .insert("maison".into(), vec![entry("maison", "fr", "house")]);
        let mut d = dict(m);
        let opts = LookupOptions {
            langs: vec![code("en")],
            ..Default::default()
        };
        assert!(d.lookup("maison", &opts).unwrap().is_none());
        assert!(
            d.lookup("zzqqxx", &LookupOptions::default())
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn sections_follow_requested_order_and_name_unknown_codes() {
        let entries = vec![
            entry("x", "fr", "a"),
            entry("x", "de", "b"),
            entry("x", "en", "c"),
        ];
        let s = sections(entries.clone(), &[code("en"), code("fr")]);
        let codes: Vec<&str> = s.iter().map(|l| l.code.as_str()).collect();
        assert_eq!(codes, ["en", "fr"]);
        let s = sections(entries, &[]);
        let codes: Vec<&str> = s.iter().map(|l| l.code.as_str()).collect();
        assert_eq!(codes, ["fr", "de", "en"]);
        assert_eq!(s[1].name, "de");
    }

    #[test]
    fn offline_serves_stale_cache_or_errors() {
        let mut m = Mock::default();
        m.pages
            .insert("maison".into(), vec![entry("maison", "fr", "house")]);
        let mut d = dict(m);
        d.lookup("maison", &LookupOptions::default())
            .unwrap()
            .unwrap();

        // Same cache, source now offline, entry expired (clock jumps 60 days).
        let cache = std::mem::replace(&mut d.cache, Cache::open_in_memory().unwrap());
        let offline = Mock {
            offline: true,
            ..Default::default()
        };
        let mut d =
            Dictionary::new(cache, vec![Box::new(offline)]).with_clock(|| 1_000_000 + 60 * 86_400);
        let r = d
            .lookup("maison", &LookupOptions::default())
            .unwrap()
            .unwrap();
        assert!(r.provenance.stale && r.provenance.cached);
        assert_eq!(r.provenance.fetched_at, 1_000_000);

        let err = d.lookup("courir", &LookupOptions::default()).unwrap_err();
        assert!(matches!(err, Error::Source(SourceError::Offline { .. })));
    }

    fn pack_dict() -> Dictionary {
        Dictionary::new(Cache::open_in_memory().unwrap(), Vec::new())
            .with_packs(vec![crate::pack::testpack::pack()])
    }

    #[test]
    fn bilingual_needs_a_pack_and_picks_the_other_language() {
        let d = dict(Mock::default());
        assert!(matches!(
            d.bilingual("run", &code("fr"), None),
            Err(Error::NoPack)
        ));
        let d = pack_dict();
        let e = d.bilingual("course", &code("en"), None).unwrap().unwrap();
        assert_eq!(e.source_lang, code("fr"));
        assert_eq!(e.query, "course");
        assert!(d.bilingual("course", &code("fr"), None).unwrap().is_none());
        assert!(d.bilingual("nothing", &code("fr"), None).unwrap().is_none());
        // Source language restriction.
        assert!(
            d.bilingual("course", &code("en"), Some(&code("en")))
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn pack_overview_and_definition() {
        let mut d = pack_dict();
        let ov = d.overview("RUN", None).unwrap().unwrap();
        assert_eq!(ov.query, "RUN");
        assert_eq!(ov.schema, 2);
        assert!(ov.notice.is_none());
        assert!(ov.more.contains(&"--fr".to_owned()));
        let def = d.definition("courír", Some(code("fr"))).unwrap().unwrap();
        assert_eq!(def.headword, "courir");
        assert_eq!(def.source, "pack");
        assert!(def.pack.is_some() && def.provenance.is_none());
        // "nothing" is in no pack and there are no REST sources: not found.
        assert!(d.overview("zzz", None).unwrap().is_none());
        assert!(d.definition("courir", Some(code("en"))).unwrap().is_none());
    }

    #[test]
    fn definition_falls_back_to_rest() {
        let mut m = Mock::default();
        m.pages
            .insert("maison".into(), vec![entry("maison", "fr", "house")]);
        let mut d = dict(m);
        let def = d.definition("maison", None).unwrap().unwrap();
        assert_eq!(def.source, "wiktionary");
        assert!(def.pack.is_none());
        let p = def.provenance.as_ref().unwrap();
        assert!(!p.cached && !p.stale);
        assert_eq!(def.lang, code("fr"));
        assert_eq!(def.sections[0].pos_label, "noun");
        assert_eq!(def.sections[0].senses[0].gloss, "house");
        assert!(d.definition("maison", Some(code("en"))).unwrap().is_none());
        assert!(d.definition("zzqqxx", None).unwrap().is_none());
    }

    #[test]
    fn overview_without_pack_is_a_rest_definition_card_with_notice() {
        let mut m = Mock::default();
        m.pages
            .insert("maison".into(), vec![entry("maison", "fr", "house")]);
        let mut d = dict(m);
        let ov = d.overview("maison", None).unwrap().unwrap();
        assert_eq!(ov.notice.as_deref(), Some(NO_PACK_NOTICE));
        assert_eq!(ov.cards.len(), 1);
        let Card::Definition {
            headword, senses, ..
        } = &ov.cards[0]
        else {
            panic!("definition card expected");
        };
        assert_eq!(headword, "maison");
        assert_eq!(senses[0].gloss, "house");
        assert!(d.overview("zzqqxx", None).unwrap().is_none());
    }

    #[test]
    fn offline_never_touches_the_rest_source() {
        let mut m = Mock::default();
        m.pages
            .insert("maison".into(), vec![entry("maison", "fr", "house")]);
        // No pack: overview and definition fail with NoPack, nothing fetched.
        let mut d = dict(m).offline(true);
        assert!(matches!(d.overview("maison", None), Err(Error::NoPack)));
        assert!(matches!(d.definition("maison", None), Err(Error::NoPack)));

        // With a pack: packs answer, an unknown word is not found.
        let mut d = Dictionary::new(
            Cache::open_in_memory().unwrap(),
            vec![Box::new(Mock::default())],
        )
        .with_packs(vec![crate::pack::testpack::pack()])
        .offline(true);
        assert!(d.overview("run", None).unwrap().is_some());
        assert!(d.definition("run", None).unwrap().is_some());
        assert!(d.overview("maison", None).unwrap().is_none());
        assert!(d.definition("maison", None).unwrap().is_none());
    }

    #[test]
    fn suggest_merges_packs_and_needs_one() {
        assert!(matches!(
            dict(Mock::default()).suggest("ru", None, 5),
            Err(Error::NoPack)
        ));
        let d = pack_dict();
        let s = d.suggest("cou", None, 50).unwrap();
        assert_eq!(s.len(), 3);
        assert!(s.iter().all(|x| x.matched == SuggestMatch::Prefix));
        assert_eq!(d.suggest("run", None, 1).unwrap()[0].word, "run");
        assert!(d.suggest("", None, 5).unwrap().is_empty());
    }

    #[test]
    fn suggest_falls_back_to_fuzzy_only_when_empty() {
        let d = pack_dict();
        let s = d.suggest("courri", None, 5).unwrap();
        assert_eq!(s[0].word, "courir");
        assert!(s.iter().all(|x| x.matched == SuggestMatch::Fuzzy));
        assert!(d.suggest("zzzzzz", None, 5).unwrap().is_empty());
        assert!(matches!(
            dict(Mock::default()).fuzzy("courri", None, 5),
            Err(Error::NoPack)
        ));
        assert_eq!(d.fuzzy("courri", None, 1).unwrap().len(), 1);
    }

    #[test]
    fn audio_picks_by_accent_and_needs_a_pack() {
        let d = pack_dict();
        let (word, lang, a) = d.audio("run", None, None).unwrap().unwrap();
        assert_eq!((word.as_str(), lang.as_str()), ("run", "en"));
        assert_eq!(a.file, "En-uk-run.ogg", "BrE by default");
        let (_, _, a) = d.audio("ran", None, Some("ame")).unwrap().unwrap();
        assert_eq!(
            a.file, "En-us-run.ogg",
            "inflection, accent case-insensitive"
        );
        // A word with recordings in French only: -l picks the language.
        let (_, lang, a) = d.audio("course", None, None).unwrap().unwrap();
        assert_eq!((lang.as_str(), a.accents[0].as_str()), ("fr", "France"));
        assert!(
            d.audio("course", Some(&code("en")), None)
                .unwrap()
                .is_none()
        );
        // Found word without recordings, and unknown word.
        assert!(d.audio("courir", None, None).unwrap().is_none());
        assert!(d.audio("zzzz", None, None).unwrap().is_none());
        assert!(matches!(
            dict(Mock::default()).audio("run", None, None),
            Err(Error::NoPack)
        ));
    }
}
