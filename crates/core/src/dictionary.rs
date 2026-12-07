//! The facade every front-end calls: query normalization, cache, sources.

use crate::Error;
use crate::cache::{Cache, Ttl, now_unix};
use crate::model::{
    Entry, JSON_SCHEMA_VERSION, Lang, LanguageSection, LookupResult, MatchKind, Provenance,
    TranslateResult, TranslationGroup,
};
use crate::normalize::{clean_query, fold_variants, strip_arabic_marks};
use crate::source::{Source, SourceError, SourceKind};

#[derive(Debug, Clone, Default)]
pub struct LookupOptions {
    /// Languages to return; empty = all supported.
    pub langs: Vec<Lang>,
    /// Also try Arabic letter-variant spellings (alef forms, ى/ي, ة/ه).
    pub fold: bool,
    /// Bypass fresh cache entries and refetch.
    pub refresh: bool,
    /// Also fetch English→target translations for the resolved word.
    pub translations: Option<Vec<Lang>>,
}

#[derive(Debug, Clone, Default)]
pub struct TranslateOptions {
    /// Target languages; empty = every supported language except English.
    pub targets: Vec<Lang>,
    pub fold: bool,
    pub refresh: bool,
}

pub struct Dictionary {
    cache: Cache,
    sources: Vec<Box<dyn Source>>,
    ttl: Ttl,
    clock: fn() -> i64,
}

/// Title variants to try, most specific first, without duplicates.
pub fn candidates(query: &str, fold: bool) -> Vec<(String, MatchKind)> {
    let exact = clean_query(query);
    let stripped = strip_arabic_marks(&exact);
    let lower = stripped.to_lowercase();
    let mut out: Vec<(String, MatchKind)> = Vec::new();
    let mut push = |s: String, k: MatchKind| {
        if !s.is_empty() && !out.iter().any(|(t, _)| *t == s) {
            out.push((s, k));
        }
    };
    push(exact, MatchKind::Exact);
    push(stripped.clone(), MatchKind::DiacriticsStripped);
    push(lower, MatchKind::Lowercased);
    if fold {
        for v in fold_variants(&stripped) {
            push(v, MatchKind::Folded);
        }
    }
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
            ttl: Ttl::default(),
            clock: now_unix,
        }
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

    /// Look up definitions. `Ok(None)`: no entry in the requested languages.
    pub fn lookup(
        &mut self,
        query: &str,
        opts: &LookupOptions,
    ) -> Result<Option<LookupResult>, Error> {
        let langs = if opts.langs.is_empty() {
            Lang::ALL.to_vec()
        } else {
            opts.langs.clone()
        };
        let now = (self.clock)();
        let mut last_err: Option<SourceError> = None;

        for (title, match_kind) in candidates(query, opts.fold) {
            for source in &self.sources {
                let dataset = source.id().to_owned();
                let hit = fetch(
                    &mut self.cache,
                    &self.ttl,
                    source.as_ref(),
                    &dataset,
                    &title,
                    opts.refresh,
                    now,
                    |c, d, t| c.entries(d, t),
                    |s, t| s.lookup(t),
                    |c, d, k, t, data, now| c.store_entries(d, k, t, data, now),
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
                let languages = sections(hit.data, &langs);
                if languages.is_empty() {
                    continue;
                }
                let mut result = LookupResult {
                    schema: JSON_SCHEMA_VERSION,
                    found: true,
                    query: query.to_owned(),
                    resolved: title.clone(),
                    match_kind,
                    provenance: Provenance {
                        source: source.id().to_owned(),
                        cached: hit.cached,
                        stale: hit.stale,
                        fetched_at: hit.fetched_at,
                    },
                    languages,
                    translations: None,
                };
                if let Some(targets) = &opts.translations {
                    let topts = TranslateOptions {
                        targets: targets.clone(),
                        fold: false,
                        refresh: opts.refresh,
                    };
                    // Definitions succeeded; a translation failure shouldn't hide them.
                    result.translations = self.translate(&title, &topts).ok().flatten();
                }
                return Ok(Some(result));
            }
        }
        match last_err {
            Some(e) => Err(e.into()),
            None => Ok(None),
        }
    }

    /// English → target-language equivalents. `Ok(None)`: none found.
    pub fn translate(
        &mut self,
        query: &str,
        opts: &TranslateOptions,
    ) -> Result<Option<TranslateResult>, Error> {
        let targets: Vec<Lang> = if opts.targets.is_empty() {
            Lang::ALL.into_iter().filter(|l| *l != Lang::En).collect()
        } else {
            opts.targets.clone()
        };
        let now = (self.clock)();
        let mut last_err: Option<SourceError> = None;

        for (title, match_kind) in candidates(query, opts.fold) {
            for source in self.sources.iter().filter(|s| s.has_translations()) {
                let dataset = format!("{}/translations", source.id());
                let hit = fetch(
                    &mut self.cache,
                    &self.ttl,
                    source.as_ref(),
                    &dataset,
                    &title,
                    opts.refresh,
                    now,
                    |c, d, t| c.translations(d, t),
                    |s, t| s.translations(t),
                    |c, d, k, t, data, now| c.store_translations(d, k, t, data, now),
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
                let groups = filter_groups(hit.data, &targets);
                if !groups.iter().any(|g| !g.translations.is_empty()) {
                    continue;
                }
                return Ok(Some(TranslateResult {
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
                    targets,
                    groups,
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
#[allow(clippy::too_many_arguments)]
fn fetch<T>(
    cache: &mut Cache,
    ttl: &Ttl,
    source: &dyn Source,
    dataset: &str,
    title: &str,
    refresh: bool,
    now: i64,
    read: impl Fn(&Cache, &str, &str) -> Result<T, Error>,
    get: impl Fn(&dyn Source, &str) -> Result<Option<T>, SourceError>,
    store: impl Fn(&mut Cache, &str, SourceKind, &str, &T, i64) -> Result<(), Error>,
) -> Result<Option<Hit<T>>, Error> {
    if source.kind() == SourceKind::Offline {
        // Offline data is authoritative and local: no TTL bookkeeping.
        return Ok(get(source, title)?.map(|data| Hit {
            data,
            cached: true,
            stale: false,
            fetched_at: now,
        }));
    }

    let status = cache.status(dataset, title)?;
    if let Some(st) = status
        && !refresh
        && ttl.is_fresh(&st, now)
    {
        return Ok(if st.found {
            Some(Hit {
                data: read(cache, dataset, title)?,
                cached: true,
                stale: false,
                fetched_at: st.fetched_at,
            })
        } else {
            None
        });
    }

    match get(source, title) {
        Ok(Some(data)) => {
            store(cache, dataset, source.kind(), title, &data, now)?;
            Ok(Some(Hit {
                data,
                cached: false,
                stale: false,
                fetched_at: now,
            }))
        }
        Ok(None) => {
            cache.store_not_found(dataset, source.kind(), title, now)?;
            Ok(None)
        }
        Err(e) if e.is_transient() => match status {
            // Unreachable: serve whatever we had, flagged stale.
            Some(st) if st.found => Ok(Some(Hit {
                data: read(cache, dataset, title)?,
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

fn sections(entries: Vec<Entry>, langs: &[Lang]) -> Vec<LanguageSection> {
    let mut out = Vec::new();
    for lang in Lang::ALL.into_iter().filter(|l| langs.contains(l)) {
        let entries: Vec<Entry> = entries.iter().filter(|e| e.lang == lang).cloned().collect();
        if !entries.is_empty() {
            out.push(LanguageSection {
                code: lang,
                name: lang.name(),
                entries,
            });
        }
    }
    out
}

fn filter_groups(groups: Vec<TranslationGroup>, targets: &[Lang]) -> Vec<TranslationGroup> {
    groups
        .into_iter()
        .filter_map(|mut g| {
            g.translations.retain(|t| targets.contains(&t.lang));
            (!g.translations.is_empty() || !g.see.is_empty()).then_some(g)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::Mutex;

    use super::*;
    use crate::model::{Sense, Translation};

    /// Scriptable source: title → entries; records calls; can be "offline".
    #[derive(Default)]
    struct Mock {
        pages: HashMap<String, Vec<Entry>>,
        translations: HashMap<String, Vec<TranslationGroup>>,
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
        fn translations(&self, title: &str) -> Result<Option<Vec<TranslationGroup>>, SourceError> {
            if self.offline {
                return Err(SourceError::Offline {
                    host: "mock".into(),
                    reason: "test".into(),
                });
            }
            Ok(self.translations.get(title).cloned())
        }
        fn has_translations(&self) -> bool {
            true
        }
    }

    fn entry(word: &str, lang: Lang, gloss: &str) -> Entry {
        Entry {
            word: word.into(),
            lang,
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
        let c = candidates("كِتَاب", false);
        assert_eq!(
            c,
            vec![
                ("كِتَاب".into(), MatchKind::Exact),
                ("كتاب".into(), MatchKind::DiacriticsStripped)
            ]
        );
        assert_eq!(
            candidates("Maison", false)[1],
            ("maison".into(), MatchKind::Lowercased)
        );
        assert_eq!(candidates("run", false).len(), 1);
        assert_eq!(
            candidates("مدرسة", true)[1],
            ("مدرسه".into(), MatchKind::Folded)
        );
        assert_eq!(candidates("مدرسة", false).len(), 1);
    }

    #[test]
    fn diacritized_query_falls_back_to_stripped_title() {
        let mut m = Mock::default();
        m.pages
            .insert("كتاب".into(), vec![entry("كتاب", Lang::Ar, "book")]);
        let mut d = dict(m);
        let r = d
            .lookup("كِتَاب", &LookupOptions::default())
            .unwrap()
            .unwrap();
        assert_eq!(r.resolved, "كتاب");
        assert_eq!(r.match_kind, MatchKind::DiacriticsStripped);
        assert!(!r.provenance.cached);
        assert_eq!(r.languages[0].code, Lang::Ar);

        // Second time: both the negative (diacritized) and positive results are cached.
        let r = d
            .lookup("كِتَاب", &LookupOptions::default())
            .unwrap()
            .unwrap();
        assert!(r.provenance.cached);
    }

    #[test]
    fn filters_languages_and_reports_missing() {
        let mut m = Mock::default();
        m.pages
            .insert("maison".into(), vec![entry("maison", Lang::Fr, "house")]);
        let mut d = dict(m);
        let opts = LookupOptions {
            langs: vec![Lang::En],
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
    fn offline_serves_stale_cache_or_errors() {
        let mut m = Mock::default();
        m.pages
            .insert("maison".into(), vec![entry("maison", Lang::Fr, "house")]);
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

    #[test]
    fn translate_filters_targets() {
        let mut m = Mock::default();
        let t = |lang, word: &str| Translation {
            lang,
            word: word.into(),
            alt: None,
            roman: None,
            gender: None,
        };
        m.translations.insert(
            "run".into(),
            vec![TranslationGroup {
                pos: "verb".into(),
                pos_label: "Verb".into(),
                sense: Some("to move quickly".into()),
                translations: vec![t(Lang::Fr, "courir"), t(Lang::Ar, "رَكَضَ")],
                see: vec![],
            }],
        );
        let mut d = dict(m);
        let r = d
            .translate(
                "run",
                &TranslateOptions {
                    targets: vec![Lang::Fr],
                    ..Default::default()
                },
            )
            .unwrap()
            .unwrap();
        assert_eq!(r.groups[0].translations, vec![t(Lang::Fr, "courir")]);
        let all = d
            .translate("run", &TranslateOptions::default())
            .unwrap()
            .unwrap();
        assert!(all.provenance.cached);
        assert_eq!(all.targets, vec![Lang::Fr, Lang::Ar]);
        assert_eq!(all.groups[0].translations.len(), 2);
        assert!(
            d.translate("zzqqxx", &TranslateOptions::default())
                .unwrap()
                .is_none()
        );
    }
}
