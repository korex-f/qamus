//! Pronunciation recordings: on-demand download from Wikimedia Commons into
//! a cache, and the choice of which recording to play.
//!
//! The pack only lists files (see [`Audio`]); nothing is bundled. Playback is
//! a front-end concern. The network part sits behind [`Http`] so tests never
//! touch it.

use std::io::{Read, Write};

/// Whether `rel` is an acceptable path under the Commons upload base: not
/// empty or absolute, at most 300 bytes, no `.`/`..`/empty segment (also
/// percent-encoded), no query, fragment, backslash, whitespace or control
/// characters. A `..` inside a file name ("etc..wav") is fine.
pub fn valid_rel_path(rel: &str) -> bool {
    !rel.is_empty()
        && rel.len() <= 300
        && !rel.contains(['?', '#', '\\'])
        && !rel.chars().any(|c| c.is_control() || c.is_whitespace())
        && rel.split('/').all(|seg| {
            let seg = seg.to_ascii_lowercase().replace("%2e", ".");
            !seg.is_empty() && seg != "." && seg != ".."
        })
}
use std::path::{Path, PathBuf};
use std::time::Duration;

use sha2::{Digest, Sha256};

use crate::entry::{AUDIO_BASE, Audio};
use crate::install::hex;
use crate::pack::normalize_accent;
use crate::paths;
use crate::source::SourceError;
use crate::source::wiktionary::USER_AGENT;
use crate::{Error, LangCode};

/// The only host recordings are fetched from.
pub const HOST: &str = "upload.wikimedia.org";
/// Largest recording accepted (bytes); a download beyond it is aborted.
pub const MAX_BYTES: u64 = 2 * 1024 * 1024;
/// Longest URL accepted.
const MAX_URL: usize = 400;

/// Container of the file to fetch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Ogg,
    Mp3,
}

impl Format {
    pub fn ext(self) -> &'static str {
        match self {
            Format::Ogg => "ogg",
            Format::Mp3 => "mp3",
        }
    }

    fn url(self, a: &Audio) -> &str {
        match self {
            Format::Ogg => &a.ogg_url,
            Format::Mp3 => &a.mp3_url,
        }
    }
}

/// The network side of [`fetch_with`]: open `url` for reading.
pub trait Http {
    fn open(&self, url: &str) -> Result<Box<dyn Read>, SourceError>;
}

/// Real HTTP: `ureq`, the qamus User-Agent, 5 s connect and 15 s total
/// timeouts, no redirects (a redirect could leave the Commons host).
pub struct UreqHttp {
    agent: ureq::Agent,
}

impl Default for UreqHttp {
    fn default() -> Self {
        Self::new()
    }
}

impl UreqHttp {
    pub fn new() -> Self {
        let agent = ureq::Agent::config_builder()
            .user_agent(USER_AGENT)
            .timeout_connect(Some(Duration::from_secs(5)))
            .timeout_global(Some(Duration::from_secs(15)))
            .max_redirects(0)
            .http_status_as_error(false)
            .build()
            .into();
        Self { agent }
    }
}

fn source_err(e: ureq::Error) -> SourceError {
    let offline = |reason: String| SourceError::Offline {
        host: HOST.into(),
        reason,
    };
    match e {
        ureq::Error::Timeout(t) => offline(format!("timed out ({t})")),
        ureq::Error::HostNotFound => offline("host not found (are you offline?)".into()),
        ureq::Error::ConnectionFailed => offline("connection failed".into()),
        ureq::Error::Io(io) => offline(io.to_string()),
        other => offline(other.to_string()),
    }
}

impl Http for UreqHttp {
    fn open(&self, url: &str) -> Result<Box<dyn Read>, SourceError> {
        let resp = self.agent.get(url).call().map_err(source_err)?;
        let status = resp.status().as_u16();
        match status {
            200 => Ok(Box::new(resp.into_body().into_reader())),
            429 => Err(SourceError::RateLimited {
                host: HOST.into(),
                retry_after: None,
            }),
            _ => Err(SourceError::Http {
                host: HOST.into(),
                status,
            }),
        }
    }
}

/// `url` relative to the Commons base, only for an https URL on exactly
/// [`HOST`] under that base (no `..`, query, fragment, backslash,
/// whitespace or control character).
fn checked_rel(url: &str) -> Result<&str, Error> {
    let refuse = |why: &str| Error::Audio(format!("refusing to fetch {url:?}: {why}"));
    if url.len() > MAX_URL {
        return Err(refuse("URL too long"));
    }
    let Some(rel) = url.strip_prefix(AUDIO_BASE) else {
        return Err(refuse(&format!(
            "only https://{HOST}/wikipedia/commons/ is allowed"
        )));
    };
    if !valid_rel_path(rel) {
        return Err(refuse("unexpected characters in the path"));
    }
    Ok(rel)
}

/// Cache file of a recording: `<dir>/<sha256 of the relative path>.<ext>`.
pub fn cache_file(dir: &Path, audio: &Audio, format: Format) -> Result<PathBuf, Error> {
    let rel = checked_rel(format.url(audio))?;
    let name = hex(&Sha256::digest(rel.as_bytes()));
    Ok(dir.join(format!("{name}.{}", format.ext())))
}

/// Default cache directory: `$XDG_CACHE_HOME/qamus/audio`.
pub fn cache_dir() -> Result<PathBuf, Error> {
    paths::cache_dir()
        .map(|d| d.join("audio"))
        .ok_or(Error::NoCacheDir)
}

/// Download `audio` (or reuse the cache) and return the local file. See
/// [`fetch_with`]; this uses [`UreqHttp`] and [`cache_dir`].
pub fn fetch(
    audio: &Audio,
    format: Format,
    refresh: bool,
    offline: bool,
) -> Result<PathBuf, Error> {
    fetch_with(
        &UreqHttp::new(),
        &cache_dir()?,
        audio,
        format,
        refresh,
        offline,
    )
}

/// The recording as a local file under `dir`. A cached file is served as is
/// (unless `refresh`); with `offline` only the cache is used and a missing
/// file is an offline error. Otherwise the file is streamed into a `.part`
/// file (at most [`MAX_BYTES`]: beyond that the download is aborted and
/// deleted) and renamed into place.
pub fn fetch_with(
    http: &dyn Http,
    dir: &Path,
    audio: &Audio,
    format: Format,
    refresh: bool,
    offline: bool,
) -> Result<PathBuf, Error> {
    let url = format.url(audio);
    let path = cache_file(dir, audio, format)?;
    let cached = path.metadata().is_ok_and(|m| m.is_file() && m.len() > 0);
    if cached && (offline || !refresh) {
        return Ok(path);
    }
    if offline {
        return Err(SourceError::Offline {
            host: HOST.into(),
            reason: "offline mode and the recording is not in the cache".into(),
        }
        .into());
    }
    std::fs::create_dir_all(dir)?;
    let part = path.with_extension(format!("{}.{}.part", format.ext(), std::process::id()));
    let result = download(http, url, &part);
    match result.and_then(|()| std::fs::rename(&part, &path).map_err(Error::from)) {
        Ok(()) => Ok(path),
        Err(e) => {
            let _ = std::fs::remove_file(&part);
            Err(e)
        }
    }
}

fn download(http: &dyn Http, url: &str, part: &Path) -> Result<(), Error> {
    let reader = http.open(url)?;
    let mut out = std::fs::File::create(part)?;
    let copied = std::io::copy(&mut reader.take(MAX_BYTES + 1), &mut out)?;
    out.flush()?;
    if copied > MAX_BYTES {
        return Err(Error::Audio(format!(
            "the recording is larger than {} MiB, aborted",
            MAX_BYTES / (1024 * 1024)
        )));
    }
    if copied == 0 {
        return Err(Error::Audio("the server sent an empty file".into()));
    }
    Ok(())
}

/// Pick a recording: the requested accent (case-insensitive; `uk`/`us` and
/// the like count as BrE/AmE), else BrE, else the first.
pub fn choose(list: &[Audio], accent: Option<&str>) -> Option<Audio> {
    let has = |a: &Audio, want: &str| {
        a.accents
            .iter()
            .any(|x| normalize_accent(x).eq_ignore_ascii_case(want))
    };
    accent
        .map(normalize_accent)
        .and_then(|want| list.iter().find(|a| has(a, &want)))
        .or_else(|| list.iter().find(|a| has(a, "BrE")))
        .or_else(|| list.first())
        .cloned()
}

/// What [`crate::Dictionary::audio`] returns: headword, its language and the
/// recording chosen.
pub type Chosen = (String, LangCode, Audio);

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::io::Cursor;

    #[test]
    fn rel_path_segments() {
        assert!(valid_rel_path("1/1f/En-uk-dictionary.ogg"));
        // ".." inside a file name is fine (Lingua Libre "etc..wav").
        assert!(valid_rel_path(
            "transcoded/a/ab/LL-Q150_(fra)-X-etc..wav/LL-Q150_(fra)-X-etc..wav.ogg"
        ));
        for bad in [
            "",
            "/a.ogg",
            "../a.ogg",
            "a/../b.ogg",
            "a/./b.ogg",
            "a//b.ogg",
            "a/%2e%2E/b.ogg",
            "a/b.ogg?x=1",
            "a/b.ogg#f",
            "a\\b.ogg",
            "a/b c.ogg",
            "a/b\u{7}.ogg",
        ] {
            assert!(!valid_rel_path(bad), "{bad:?}");
        }
        assert!(!valid_rel_path(&"a".repeat(301)));
    }

    use super::*;

    struct Mock {
        body: Vec<u8>,
        urls: RefCell<Vec<String>>,
        fail: Option<u16>,
    }

    impl Mock {
        fn ok(body: &[u8]) -> Self {
            Mock {
                body: body.to_vec(),
                urls: RefCell::new(Vec::new()),
                fail: None,
            }
        }
        fn calls(&self) -> usize {
            self.urls.borrow().len()
        }
    }

    impl Http for Mock {
        fn open(&self, url: &str) -> Result<Box<dyn Read>, SourceError> {
            self.urls.borrow_mut().push(url.to_owned());
            if let Some(status) = self.fail {
                return Err(SourceError::Http {
                    host: HOST.into(),
                    status,
                });
            }
            Ok(Box::new(Cursor::new(self.body.clone())))
        }
    }

    fn rec(file: &str, accents: &[&str]) -> Audio {
        Audio::new(
            file.into(),
            &format!("a/b/{file}"),
            &format!("transcoded/a/b/{file}.mp3"),
            accents.iter().map(|a| (*a).to_owned()).collect(),
        )
        .unwrap()
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        v.sort();
        v
    }

    #[test]
    fn downloads_then_serves_from_the_cache() {
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("audio");
        let a = rec("En-uk-x.ogg", &["BrE"]);
        let http = Mock::ok(b"OggS data");
        let p = fetch_with(&http, &cache, &a, Format::Ogg, false, false).unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), b"OggS data");
        assert!(p.extension().is_some_and(|e| e == "ogg"));
        assert_eq!(
            http.urls.borrow()[0],
            "https://upload.wikimedia.org/wikipedia/commons/a/b/En-uk-x.ogg"
        );
        // Cache hit: no second request, same path.
        let p2 = fetch_with(&http, &cache, &a, Format::Ogg, false, false).unwrap();
        assert_eq!(p, p2);
        assert_eq!(http.calls(), 1);
        // refresh refetches; the mp3 is a different cache file.
        fetch_with(&http, &cache, &a, Format::Ogg, true, false).unwrap();
        assert_eq!(http.calls(), 2);
        let m = fetch_with(&http, &cache, &a, Format::Mp3, false, false).unwrap();
        assert_ne!(m, p);
        assert!(http.urls.borrow()[2].ends_with("/transcoded/a/b/En-uk-x.ogg.mp3"));
        // No leftovers other than the two files.
        assert_eq!(names(&cache).len(), 2);
    }

    #[test]
    fn cache_name_is_the_hash_of_the_relative_path() {
        let a = rec("f.ogg", &[]);
        let p = cache_file(Path::new("/c"), &a, Format::Ogg).unwrap();
        let want = hex(&Sha256::digest(b"a/b/f.ogg"));
        assert_eq!(p, Path::new("/c").join(format!("{want}.ogg")));
    }

    #[test]
    fn size_cap_aborts_and_cleans_up() {
        let dir = tempfile::tempdir().unwrap();
        let big = vec![7u8; MAX_BYTES as usize + 1];
        let http = Mock::ok(&big);
        let e = fetch_with(
            &http,
            dir.path(),
            &rec("big.ogg", &[]),
            Format::Ogg,
            false,
            false,
        )
        .unwrap_err();
        assert!(matches!(e, Error::Audio(m) if m.contains("larger")));
        assert!(names(dir.path()).is_empty(), "no .part or final file left");
        // Exactly the cap is fine.
        let ok = Mock::ok(&big[..MAX_BYTES as usize]);
        fetch_with(
            &ok,
            dir.path(),
            &rec("big.ogg", &[]),
            Format::Ogg,
            false,
            false,
        )
        .unwrap();
    }

    #[test]
    fn empty_and_failing_downloads_leave_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let a = rec("e.ogg", &[]);
        let e = fetch_with(&Mock::ok(b""), dir.path(), &a, Format::Ogg, false, false).unwrap_err();
        assert!(matches!(e, Error::Audio(_)));
        let mut bad = Mock::ok(b"x");
        bad.fail = Some(404);
        let e = fetch_with(&bad, dir.path(), &a, Format::Ogg, false, false).unwrap_err();
        assert!(matches!(
            e,
            Error::Source(SourceError::Http { status: 404, .. })
        ));
        assert!(names(dir.path()).is_empty());
    }

    #[test]
    fn other_hosts_and_odd_paths_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let http = Mock::ok(b"x");
        let mut a = rec("f.ogg", &[]);
        for url in [
            "https://evil.example/wikipedia/commons/a/f.ogg",
            "http://upload.wikimedia.org/wikipedia/commons/a/f.ogg",
            "https://upload.wikimedia.org.evil.example/wikipedia/commons/a/f.ogg",
            "https://upload.wikimedia.org@evil.example/wikipedia/commons/a/f.ogg",
            "https://upload.wikimedia.org/wikipedia/commons/../x.ogg",
            "https://upload.wikimedia.org/wikipedia/commons/a/f.ogg?x=1",
            "https://upload.wikimedia.org/other/a/f.ogg",
        ] {
            a.ogg_url = url.to_owned();
            let e = fetch_with(&http, dir.path(), &a, Format::Ogg, false, false).unwrap_err();
            assert!(matches!(e, Error::Audio(_)), "{url}");
        }
        assert_eq!(http.calls(), 0, "nothing was requested");
    }

    #[test]
    fn offline_serves_only_the_cache() {
        let dir = tempfile::tempdir().unwrap();
        let a = rec("o.ogg", &[]);
        let http = Mock::ok(b"data");
        let e = fetch_with(&http, dir.path(), &a, Format::Ogg, false, true).unwrap_err();
        assert!(matches!(e, Error::Source(SourceError::Offline { .. })));
        assert_eq!(http.calls(), 0);
        fetch_with(&http, dir.path(), &a, Format::Ogg, false, false).unwrap();
        // Cached now: offline works, even with refresh (no network is used).
        fetch_with(&http, dir.path(), &a, Format::Ogg, true, true).unwrap();
        assert_eq!(http.calls(), 1);
    }

    #[test]
    fn chooses_the_requested_accent_else_bre_else_first() {
        let list = [
            rec("us.ogg", &["AmE"]),
            rec("uk.ogg", &["BrE"]),
            rec("au.ogg", &["AuE", "Australia"]),
        ];
        let pick = |a: Option<&str>| choose(&list, a).unwrap().file;
        assert_eq!(pick(Some("AmE")), "us.ogg");
        assert_eq!(pick(Some("ame")), "us.ogg");
        assert_eq!(pick(Some("us")), "us.ogg");
        assert_eq!(pick(Some("aue")), "au.ogg");
        assert_eq!(pick(Some("Australia")), "au.ogg");
        assert_eq!(pick(Some("Klingon")), "uk.ogg", "unknown accent: BrE");
        assert_eq!(pick(None), "uk.ogg");
        let fr = [rec("a.wav", &["France"]), rec("b.wav", &["Québec"])];
        assert_eq!(choose(&fr, None).unwrap().file, "a.wav");
        assert_eq!(choose(&fr, Some("québec")).unwrap().file, "b.wav");
        assert!(choose(&[], None).is_none());
    }
}
