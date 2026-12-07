//! The facade every front-end calls: query normalization, cache, sources.

use crate::Error;
use crate::cache::{Cache, Ttl, now_unix};
use crate::entry::{BilingualEntry, Card, DefinitionEntry, ENTRY_SCHEMA_VERSION, Overview};
use crate::model::{
    Entry, JSON_SCHEMA_VERSION, LangCode, LanguageSection, LookupResult, MatchKind, Provenance,
    lang_name,
};
use crate::normalize::{clean_query, strip_diacritics};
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
}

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
        }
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

    /// Spotlight-like overview of `query` from the packs: cards for every
    /// language the word exists in. `Ok(None)`: no pack has the word.
    pub fn overview(&self, query: &str) -> Result<Option<Overview>, Error> {
        self.require_packs()?;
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
            let hits = pack.find(query, None)?;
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
        if cards.is_empty() {
            return Ok(None);
        }
        Ok(Some(Overview {
            schema: ENTRY_SCHEMA_VERSION,
            query: query.to_owned(),
            cards,
            more,
        }))
    }

    /// Oxford-Hachette-style entry towards `target`. The source language is
    /// found by trying every pack; a headword in another language than
    /// `target` is preferred. `Ok(None)`: nothing translatable.
    pub fn bilingual(
        &self,
        query: &str,
        target: &LangCode,
    ) -> Result<Option<BilingualEntry>, Error> {
        self.require_packs()?;
        for pack in &self.packs {
            for hit in pack.find(query, None)? {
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

    /// Monolingual entry from the packs, optionally restricted to `lang`.
    /// TODO(step 5): fall back to the REST source ([`lookup`](Self::lookup))
    /// when no pack has the word.
    pub fn definition(
        &self,
        query: &str,
        lang: Option<LangCode>,
    ) -> Result<Option<DefinitionEntry>, Error> {
        self.require_packs()?;
        for pack in &self.packs {
            if let Some(hit) = pack.find(query, lang.as_ref())?.into_iter().next() {
                let mut entry = pack.definition(&hit)?;
                entry.query = query.to_owned();
                return Ok(Some(entry));
            }
        }
        Ok(None)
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
}

#[cfg(test)]
mod pack_tests {
    use super::*;
    use crate::pack::testpack;

    fn dict(with_pack: bool) -> Dictionary {
        let d = Dictionary::new(Cache::open_in_memory().unwrap(), Vec::new());
        if with_pack {
            d.with_packs(vec![testpack::pack()])
        } else {
            d
        }
    }

    fn lang(c: &str) -> LangCode {
        c.parse().unwrap()
    }

    #[test]
    fn no_pack_is_an_error() {
        assert!(matches!(dict(false).overview("run"), Err(Error::NoPack)));
        assert!(matches!(
            dict(false).bilingual("run", &lang("fr")),
            Err(Error::NoPack)
        ));
        assert!(matches!(
            dict(false).definition("run", None),
            Err(Error::NoPack)
        ));
    }

    #[test]
    fn bilingual_picks_the_other_language() {
        let d = dict(true);
        let e = d.bilingual("course", &lang("en")).unwrap().unwrap();
        assert_eq!(e.source_lang, lang("fr"));
        assert_eq!(e.query, "course");
        assert!(d.bilingual("course", &lang("fr")).unwrap().is_none());
        assert!(d.bilingual("nothing", &lang("fr")).unwrap().is_none());
    }

    #[test]
    fn overview_and_definition() {
        let d = dict(true);
        let ov = d.overview("RUN").unwrap().unwrap();
        assert_eq!(ov.query, "RUN");
        assert!(ov.more.contains(&"--fr".to_owned()));
        assert!(d.overview("zzz").unwrap().is_none());
        let def = d.definition("courír", Some(lang("fr"))).unwrap().unwrap();
        assert_eq!(def.headword, "courir");
        assert!(d.definition("courir", Some(lang("en"))).unwrap().is_none());
    }
}
