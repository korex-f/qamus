//! Installing, listing and removing data packs (`<data_dir>/packs/*.sqlite`).
//!
//! `install` streams the compressed pack through a sha256 hasher into a
//! temporary file, verifies the digest when known, stream-decompresses it
//! (pure-Rust `ruzstd`, no C zstd) into `<name>.sqlite.tmp`, validates it with
//! [`Pack::open`], then renames it atomically. Nothing here prints: progress
//! goes through a callback.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::Error;
use crate::pack::Pack;
use crate::paths;
use crate::source::wiktionary::USER_AGENT;

/// Where the release manifest lives (fixed `packs` release tag).
pub const MANIFEST_URL: &str =
    "https://github.com/korex-f/qamus/releases/download/packs/manifest.json";

/// Where to get the pack from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallSource {
    /// Look the name up in the release manifest (default).
    Manifest,
    /// A local `.sqlite.zst` (with an optional `.sha256` sibling).
    Path(PathBuf),
    /// An `http(s)` URL of a `.sqlite.zst` (optional `<url>.sha256`).
    Url(String),
}

impl InstallSource {
    /// `http://` / `https://` is a URL, anything else a path.
    pub fn from_arg(arg: &str) -> Self {
        if arg.starts_with("http://") || arg.starts_with("https://") {
            InstallSource::Url(arg.to_owned())
        } else {
            InstallSource::Path(PathBuf::from(arg))
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Manifest,
    Download,
    Decompress,
    Validate,
}

/// Minimum bytes between two progress reports in a phase.
const PROGRESS_STEP: u64 = 64 * 1024;

/// Progress report: `done` and `total` are bytes (`total` when known).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    pub phase: Phase,
    pub done: u64,
    pub total: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledPack {
    pub name: String,
    /// `pack_meta.version`, or `unknown` when the pack cannot be opened.
    pub version: String,
    pub size: u64,
    pub path: PathBuf,
}

#[derive(Debug, Deserialize)]
struct Manifest {
    packs: Vec<ManifestPack>,
}

#[derive(Debug, Deserialize)]
struct ManifestPack {
    name: String,
    url: String,
    #[serde(default)]
    sha256: Option<String>,
    #[serde(default)]
    size: Option<u64>,
    #[serde(default)]
    uncompressed_size: Option<u64>,
}

/// Install `name` into the default packs directory. Returns the pack path.
pub fn install(
    name: &str,
    source: InstallSource,
    progress: &mut dyn FnMut(Progress),
) -> Result<PathBuf, Error> {
    let dir = paths::packs_dir().ok_or(Error::NoCacheDir)?;
    install_into(&dir, name, source, progress)
}

/// Installed packs in the default directory, sorted by name.
pub fn list() -> Result<Vec<InstalledPack>, Error> {
    match paths::packs_dir() {
        Some(dir) => list_in(&dir),
        None => Ok(Vec::new()),
    }
}

/// Remove an installed pack; `Ok(false)` when it was not installed.
pub fn remove(name: &str) -> Result<bool, Error> {
    let dir = paths::packs_dir().ok_or(Error::NoCacheDir)?;
    remove_in(&dir, name)
}

fn valid_name(name: &str) -> Result<(), Error> {
    let ok = !name.is_empty()
        && name.len() <= 64
        && name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if ok {
        Ok(())
    } else {
        Err(Error::Install(format!(
            "invalid pack name '{name}' (use letters, digits, '-' and '_')"
        )))
    }
}

pub(crate) fn list_in(dir: &Path) -> Result<Vec<InstalledPack>, Error> {
    let Ok(rd) = fs::read_dir(dir) else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for path in rd.filter_map(Result::ok).map(|e| e.path()) {
        if path.extension().is_none_or(|e| e != "sqlite") || !path.is_file() {
            continue;
        }
        let name = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let version = Pack::open(&path)
            .ok()
            .and_then(|p| p.meta().get("version").cloned())
            .unwrap_or_else(|| "unknown".to_owned());
        let size = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        out.push(InstalledPack {
            name,
            version,
            size,
            path,
        });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

pub(crate) fn remove_in(dir: &Path, name: &str) -> Result<bool, Error> {
    valid_name(name)?;
    let path = dir.join(format!("{name}.sqlite"));
    match fs::remove_file(&path) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

/// What the source resolved to: a reader plus what is known about it.
struct Resolved {
    reader: Box<dyn Read>,
    total: Option<u64>,
    sha256: Option<String>,
    uncompressed: Option<u64>,
}

pub(crate) fn install_into(
    dir: &Path,
    name: &str,
    source: InstallSource,
    progress: &mut dyn FnMut(Progress),
) -> Result<PathBuf, Error> {
    valid_name(name)?;
    fs::create_dir_all(dir)?;
    let resolved = resolve(name, source, progress)?;

    let part = dir.join(format!("{name}.sqlite.zst.part"));
    let tmp = dir.join(format!("{name}.sqlite.tmp"));
    let result = run(dir, name, resolved, &part, &tmp, progress);
    let _ = fs::remove_file(&part);
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

fn run(
    dir: &Path,
    name: &str,
    mut resolved: Resolved,
    part: &Path,
    tmp: &Path,
    progress: &mut dyn FnMut(Progress),
) -> Result<PathBuf, Error> {
    // 1. Download (or copy) through the hasher.
    let mut hasher = Sha256::new();
    let mut file = File::create(part)?;
    let mut buf = vec![0u8; 64 * 1024];
    let mut done = 0u64;
    let mut reported = 0u64;
    progress(Progress {
        phase: Phase::Download,
        done,
        total: resolved.total,
    });
    loop {
        let n = resolved.reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        file.write_all(&buf[..n])?;
        done += n as u64;
        if done - reported >= PROGRESS_STEP {
            reported = done;
            progress(Progress {
                phase: Phase::Download,
                done,
                total: resolved.total,
            });
        }
    }
    progress(Progress {
        phase: Phase::Download,
        done,
        total: resolved.total,
    });
    file.flush()?;
    drop(file);

    // 2. Verify.
    let actual = hex(&hasher.finalize());
    if let Some(expected) = &resolved.sha256
        && !expected.eq_ignore_ascii_case(&actual)
    {
        return Err(Error::Checksum {
            expected: expected.to_lowercase(),
            actual,
        });
    }

    // 3. Stream-decompress.
    let compressed = File::open(part)?;
    let mut dec = ruzstd::decoding::StreamingDecoder::new(io::BufReader::new(compressed))
        .map_err(|e| Error::Install(format!("not a zstd file: {e}")))?;
    let mut out = File::create(tmp)?;
    let mut written = 0u64;
    let mut reported = 0u64;
    progress(Progress {
        phase: Phase::Decompress,
        done: 0,
        total: resolved.uncompressed,
    });
    loop {
        let n = dec
            .read(&mut buf)
            .map_err(|e| Error::Install(format!("decompression failed: {e}")))?;
        if n == 0 {
            break;
        }
        written += n as u64;
        if let Some(limit) = resolved.uncompressed
            && written > limit
        {
            return Err(Error::Install(format!(
                "decompressed data exceeds the declared size ({limit} bytes)"
            )));
        }
        out.write_all(&buf[..n])?;
        if written - reported >= PROGRESS_STEP {
            reported = written;
            progress(Progress {
                phase: Phase::Decompress,
                done: written,
                total: resolved.uncompressed,
            });
        }
    }
    progress(Progress {
        phase: Phase::Decompress,
        done: written,
        total: resolved.uncompressed,
    });
    out.sync_all()?;
    drop(out);

    // 4. Validate the schema, 5. publish atomically.
    progress(Progress {
        phase: Phase::Validate,
        done: 0,
        total: None,
    });
    Pack::open(tmp).map_err(|e| match e {
        Error::PackSchema { .. } => e,
        other => Error::Install(format!(
            "the downloaded file is not a valid qamus data pack ({})",
            root_message(&other)
        )),
    })?;
    let dest = dir.join(format!("{name}.sqlite"));
    fs::rename(tmp, &dest)?;
    Ok(dest)
}

/// Message of the innermost cause, so wrapped errors are not repeated.
fn root_message(err: &dyn std::error::Error) -> String {
    let mut cur = err;
    while let Some(next) = cur.source() {
        cur = next;
    }
    let msg = cur.to_string();
    match msg
        .strip_prefix("Error code ")
        .and_then(|m| m.split_once(": "))
    {
        Some((_, rest)) => rest.to_owned(),
        None => msg,
    }
}

fn resolve(
    name: &str,
    source: InstallSource,
    progress: &mut dyn FnMut(Progress),
) -> Result<Resolved, Error> {
    match source {
        InstallSource::Manifest => {
            progress(Progress {
                phase: Phase::Manifest,
                done: 0,
                total: None,
            });
            let mut body = Vec::new();
            http_get(MANIFEST_URL)?
                .0
                .take(4 * 1024 * 1024)
                .read_to_end(&mut body)?;
            let manifest: Manifest = serde_json::from_slice(&body)
                .map_err(|e| Error::Install(format!("malformed manifest: {e}")))?;
            let entry = manifest
                .packs
                .into_iter()
                .find(|p| p.name == name)
                .ok_or_else(|| Error::Install(format!("no pack named '{name}' in the manifest")))?;
            let (reader, len) = http_get(&entry.url)?;
            Ok(Resolved {
                reader,
                total: entry.size.or(len),
                sha256: entry.sha256.as_deref().and_then(parse_sha),
                uncompressed: entry.uncompressed_size,
            })
        }
        InstallSource::Path(path) => {
            let file = File::open(&path)
                .map_err(|e| Error::Install(format!("cannot open {}: {e}", path.display())))?;
            let total = file.metadata().ok().map(|m| m.len());
            let mut side = path.clone().into_os_string();
            side.push(".sha256");
            let sha256 = fs::read_to_string(PathBuf::from(side))
                .ok()
                .as_deref()
                .and_then(parse_sha);
            Ok(Resolved {
                reader: Box::new(file),
                total,
                sha256,
                uncompressed: None,
            })
        }
        InstallSource::Url(url) => {
            let (reader, total) = http_get(&url)?;
            // A missing sibling just means "unknown".
            let sha256 = http_get(&format!("{url}.sha256")).ok().and_then(|(r, _)| {
                let mut s = String::new();
                r.take(4096).read_to_string(&mut s).ok()?;
                parse_sha(&s)
            });
            Ok(Resolved {
                reader,
                total,
                sha256,
                uncompressed: None,
            })
        }
    }
}

/// GET with a connect timeout only: pack downloads can take minutes.
fn http_get(url: &str) -> Result<(Box<dyn Read>, Option<u64>), Error> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .user_agent(USER_AGENT)
        .timeout_connect(Some(Duration::from_secs(10)))
        .build()
        .into();
    let resp = agent
        .get(url)
        .call()
        .map_err(|e| Error::Install(format!("cannot fetch {url}: {e}")))?;
    let len = resp.body().content_length();
    let reader = resp.into_body().into_with_config().limit(u64::MAX).reader();
    Ok((Box::new(reader), len))
}

/// First whitespace-separated token if it is 64 hex digits.
fn parse_sha(text: &str) -> Option<String> {
    let tok = text.split_whitespace().next()?;
    (tok.len() == 64 && tok.bytes().all(|b| b.is_ascii_hexdigit())).then(|| tok.to_lowercase())
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use rusqlite::Connection;
    use ruzstd::encoding::{CompressionLevel, compress_to_vec};

    use super::*;
    use crate::pack::PACK_SCHEMA_SQL;

    /// Bytes of a valid pack database.
    fn pack_bytes(dir: &Path) -> Vec<u8> {
        let path = dir.join("src.sqlite");
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(PACK_SCHEMA_SQL).unwrap();
        conn.execute_batch(
            "INSERT INTO pack_meta VALUES ('name','en-fr'),('schema','1'),('version','v-test');",
        )
        .unwrap();
        drop(conn);
        fs::read(path).unwrap()
    }

    fn write_zst(dir: &Path, raw: &[u8]) -> PathBuf {
        let p = dir.join("in.sqlite.zst");
        fs::write(
            &p,
            compress_to_vec(Cursor::new(raw), CompressionLevel::Fastest),
        )
        .unwrap();
        p
    }

    fn sha(bytes: &[u8]) -> String {
        hex(&Sha256::digest(bytes))
    }

    fn noop(_: Progress) {}

    #[test]
    fn installs_lists_and_removes() {
        let src = tempfile::tempdir().unwrap();
        let packs = tempfile::tempdir().unwrap();
        let zst = write_zst(src.path(), &pack_bytes(src.path()));
        let digest = sha(&fs::read(&zst).unwrap());
        fs::write(
            src.path().join("in.sqlite.zst.sha256"),
            format!("{digest}  in.sqlite.zst\n"),
        )
        .unwrap();

        let mut phases = Vec::new();
        let dest = install_into(packs.path(), "en-fr", InstallSource::Path(zst), &mut |p| {
            if phases.last() != Some(&p.phase) {
                phases.push(p.phase);
            }
        })
        .unwrap();
        assert_eq!(dest, packs.path().join("en-fr.sqlite"));
        assert_eq!(
            phases,
            [Phase::Download, Phase::Decompress, Phase::Validate]
        );
        // No temp leftovers.
        let names: Vec<_> = fs::read_dir(packs.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["en-fr.sqlite"]);

        let l = list_in(packs.path()).unwrap();
        assert_eq!(l.len(), 1);
        assert_eq!(
            (l[0].name.as_str(), l[0].version.as_str()),
            ("en-fr", "v-test")
        );
        assert!(l[0].size > 0);
        assert!(Pack::open(&dest).is_ok());

        assert!(remove_in(packs.path(), "en-fr").unwrap());
        assert!(!remove_in(packs.path(), "en-fr").unwrap());
        assert!(list_in(packs.path()).unwrap().is_empty());
        assert!(remove_in(packs.path(), "../x").is_err());
    }

    #[test]
    fn checksum_mismatch_deletes_everything() {
        let src = tempfile::tempdir().unwrap();
        let packs = tempfile::tempdir().unwrap();
        let zst = write_zst(src.path(), &pack_bytes(src.path()));
        fs::write(src.path().join("in.sqlite.zst.sha256"), "0".repeat(64)).unwrap();
        let err =
            install_into(packs.path(), "en-fr", InstallSource::Path(zst), &mut noop).unwrap_err();
        assert!(matches!(err, Error::Checksum { .. }), "{err}");
        assert_eq!(fs::read_dir(packs.path()).unwrap().count(), 0);
    }

    #[test]
    fn bad_schema_is_rejected_and_cleaned_up() {
        let src = tempfile::tempdir().unwrap();
        let packs = tempfile::tempdir().unwrap();
        let path = src.path().join("bad.sqlite");
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch("CREATE TABLE pack_meta(key,value); PRAGMA user_version = 99;")
            .unwrap();
        drop(conn);
        let zst = write_zst(src.path(), &fs::read(path).unwrap());
        let err =
            install_into(packs.path(), "en-fr", InstallSource::Path(zst), &mut noop).unwrap_err();
        assert!(matches!(err, Error::PackSchema { found: 99, .. }), "{err}");
        assert_eq!(fs::read_dir(packs.path()).unwrap().count(), 0);
    }

    #[test]
    fn non_sqlite_payload_is_rejected_and_cleaned_up() {
        let src = tempfile::tempdir().unwrap();
        let packs = tempfile::tempdir().unwrap();
        let raw: Vec<u8> = (0..200_000u32)
            .map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8)
            .collect();
        let zst = write_zst(src.path(), &raw);
        let err =
            install_into(packs.path(), "en-fr", InstallSource::Path(zst), &mut noop).unwrap_err();
        assert!(matches!(err, Error::Install(_)), "{err}");
        let msg = err.to_string();
        assert!(
            msg.starts_with("install failed: the downloaded file is not a valid qamus data pack ("),
            "{msg}"
        );
        assert_eq!(msg.matches("not a database").count(), 1, "{msg}");
        assert_eq!(fs::read_dir(packs.path()).unwrap().count(), 0);
    }

    #[test]
    fn garbage_is_not_zstd() {
        let src = tempfile::tempdir().unwrap();
        let packs = tempfile::tempdir().unwrap();
        let p = src.path().join("x.zst");
        fs::write(&p, b"not zstd at all").unwrap();
        let err = install_into(packs.path(), "x", InstallSource::Path(p), &mut noop).unwrap_err();
        assert!(matches!(err, Error::Install(_)), "{err}");
        assert_eq!(fs::read_dir(packs.path()).unwrap().count(), 0);
    }

    #[test]
    fn installs_from_a_url() {
        use std::net::TcpListener;
        let src = tempfile::tempdir().unwrap();
        let packs = tempfile::tempdir().unwrap();
        let zst = fs::read(write_zst(src.path(), &pack_bytes(src.path()))).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let body = zst.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().take(2) {
                let mut s = stream.unwrap();
                let mut req = [0u8; 2048];
                let n = s.read(&mut req).unwrap();
                let first = String::from_utf8_lossy(&req[..n]).to_string();
                let (status, payload) = if first.contains(".sha256") {
                    ("404 Not Found", Vec::new())
                } else {
                    ("200 OK", body.clone())
                };
                let head = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    payload.len()
                );
                s.write_all(head.as_bytes()).unwrap();
                s.write_all(&payload).unwrap();
            }
        });
        let url = format!("http://127.0.0.1:{port}/en-fr.sqlite.zst");
        install_into(packs.path(), "en-fr", InstallSource::Url(url), &mut noop).unwrap();
        assert!(packs.path().join("en-fr.sqlite").is_file());
    }

    #[test]
    fn source_args_and_sha_parsing() {
        assert_eq!(
            InstallSource::from_arg("https://x/y.zst"),
            InstallSource::Url("https://x/y.zst".into())
        );
        assert_eq!(
            InstallSource::from_arg("./y.zst"),
            InstallSource::Path("./y.zst".into())
        );
        assert!(parse_sha("abc").is_none());
        assert_eq!(
            parse_sha(&format!("{}  f\n", "AB".repeat(32))),
            Some("ab".repeat(32))
        );
    }
}
