//! qamus-pack: builds the en-fr data pack from Kaikki (wiktextract) dumps.
//! A maintainer tool; it is not part of the `qamus` CLI. See AGENTS.md
//! ("Importer") for the algorithms.

pub mod audio;
pub mod common;
pub mod db;
pub mod english;
pub mod french;
pub mod kaikki;
pub mod senses;
pub mod tatoeba;
pub mod text;

use std::fs::File;
use std::io::{BufRead, BufReader, ErrorKind};
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use flate2::read::GzDecoder;

use common::{InputStats, ReverseIndex, record_stub};
use db::{COMMIT_EVERY, Db};
use kaikki::Entry;

/// Kaikki citation required by AGENTS.md ("Licensing").
pub const ATTRIBUTION: &str = "Dictionary data: Wiktionary contributors (https://en.wiktionary.org), \
licensed CC BY-SA 4.0, extracted by Wiktextract and distributed by Kaikki (https://kaikki.org). \
Citation: Tatu Ylonen, \"Wiktextract: Wiktionary as Machine-Readable Structured Data\", \
Proceedings of the 13th Conference on Language Resources and Evaluation (LREC 2022), pp. 1317-1325. \
Changes: entries were filtered, restructured and merged into an SQLite pack.";
pub const LICENSE: &str = "CC BY-SA 4.0";
/// Added to `license` when Tatoeba sentences are included.
pub const TATOEBA_LICENSE: &str = "; Tatoeba sentences: CC BY 2.0 FR";
/// Added to `attribution` when Tatoeba sentences are included.
pub const TATOEBA_ATTRIBUTION: &str = " Example sentences: Tatoeba (https://tatoeba.org), \
licensed CC BY 2.0 FR; each sentence is credited to its author (the author and translation_author \
columns of the examples table).";

#[derive(Debug, Clone)]
pub struct BuildOptions {
    pub en: PathBuf,
    pub fr: PathBuf,
    pub out: PathBuf,
    pub name: String,
    pub version: String,
    pub collocates: bool,
    pub limit: Option<usize>,
    /// Directory with the decompressed Tatoeba TSV exports (optional).
    pub tatoeba_dir: Option<PathBuf>,
    /// Tatoeba export date, recorded in `pack_meta`.
    pub tatoeba_date: String,
    /// Translation words in more than this fraction of the linked sentences of
    /// their language are not match evidence (0.01 is the CLI default).
    pub tatoeba_max_df: f64,
    /// Keep every headword. Default (false): only headwords with a translation row.
    pub full: bool,
}

#[derive(Debug, Default)]
pub struct Stats {
    pub inputs: Vec<InputStats>,
    /// `(table, rows)`.
    pub tables: Vec<(String, i64)>,
    /// `(origin, rows)` of the translations table.
    pub origins: Vec<(String, i64)>,
    pub stub_forms_resolved: usize,
    pub slimmed: Option<db::SlimStats>,
    /// Recordings dropped for a URL outside upload.wikimedia.org/wikipedia/commons/.
    pub audio_rejected: u64,
    pub tatoeba: Option<tatoeba::TatoebaStats>,
    pub elapsed_secs: f64,
    pub bytes_in: u64,
    pub bytes_out: u64,
}

impl std::fmt::Display for Stats {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for i in &self.inputs {
            writeln!(
                f,
                "{} {}: {} lines read, {} kept, {} form-of, {} malformed, {} other language, {} without senses ({} bytes)",
                i.lang,
                i.file,
                i.read,
                i.kept,
                i.form_of,
                i.malformed,
                i.other_lang,
                i.no_senses,
                i.bytes
            )?;
        }
        writeln!(f, "rows:")?;
        for (t, n) in &self.tables {
            writeln!(f, "  {t:<14} {n}")?;
        }
        writeln!(f, "translations by origin:")?;
        for (o, n) in &self.origins {
            writeln!(f, "  {o:<14} {n}")?;
        }
        writeln!(
            f,
            "form-of stubs resolved to lemmas: {}",
            self.stub_forms_resolved
        )?;
        if let Some(t) = &self.tatoeba {
            write!(f, "{t}")?;
        }
        if self.audio_rejected > 0 {
            writeln!(
                f,
                "audio entries rejected (bad URL): {}",
                self.audio_rejected
            )?;
        }
        if let Some(s) = &self.slimmed {
            writeln!(
                f,
                "slimmed (headwords without translations removed): {} headwords, {} sections, {} senses",
                s.headwords, s.sections, s.senses
            )?;
        }
        writeln!(
            f,
            "elapsed: {:.1}s; input {} bytes, pack {} bytes (ratio {:.2})",
            self.elapsed_secs,
            self.bytes_in,
            self.bytes_out,
            self.bytes_in as f64 / self.bytes_out.max(1) as f64
        )
    }
}

fn open_lines(path: &Path) -> Result<Box<dyn BufRead>> {
    let file = File::open(path).with_context(|| format!("opening {}", path.display()))?;
    let gz = path.extension().is_some_and(|e| e == "gz");
    Ok(if gz {
        Box::new(BufReader::with_capacity(1 << 20, GzDecoder::new(file)))
    } else {
        Box::new(BufReader::with_capacity(1 << 20, file))
    })
}

/// Stream `path` line by line; `f` gets each parsed entry. Malformed lines
/// (bad JSON, bad UTF-8, a truncated last line) are counted and skipped.
fn for_each_entry(
    db: &Db,
    path: &Path,
    lang: &str,
    limit: Option<usize>,
    mut f: impl FnMut(&Entry, &mut InputStats) -> Result<()>,
) -> Result<InputStats> {
    let mut st = InputStats {
        lang: lang.to_owned(),
        file: path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned()),
        bytes: std::fs::metadata(path).map(|m| m.len()).unwrap_or(0),
        ..InputStats::default()
    };
    let mut lines = open_lines(path)?.lines();
    let mut since_commit = 0usize;
    loop {
        if limit.is_some_and(|l| st.read as usize >= l) {
            break;
        }
        let line = match lines.next() {
            None => break,
            Some(Ok(l)) => l,
            Some(Err(e)) if e.kind() == ErrorKind::InvalidData => {
                st.read += 1;
                st.malformed += 1;
                continue;
            }
            Some(Err(e)) if e.kind() == ErrorKind::UnexpectedEof => {
                eprintln!("warning: {} ends early: {e}", path.display());
                break;
            }
            Some(Err(e)) => return Err(e).with_context(|| format!("reading {}", path.display())),
        };
        if line.trim().is_empty() {
            continue;
        }
        st.read += 1;
        match serde_json::from_str::<Entry>(&line) {
            Ok(entry) => f(&entry, &mut st)?,
            Err(_) => st.malformed += 1,
        }
        since_commit += 1;
        if since_commit >= COMMIT_EVERY {
            db.commit_and_continue()?;
            since_commit = 0;
        }
    }
    Ok(st)
}

/// Classify a parsed line for one language. `Some(true)` = lemma to write.
fn classify(db: &Db, lang: &str, e: &Entry, st: &mut InputStats) -> Result<bool> {
    if e.lang_code != lang || e.word.trim().is_empty() {
        st.other_lang += 1;
        return Ok(false);
    }
    if e.senses.is_empty() {
        st.no_senses += 1;
        return Ok(false);
    }
    if e.is_form_of_stub() {
        st.form_of += 1;
        record_stub(db, lang, e)?;
        return Ok(false);
    }
    st.kept += 1;
    Ok(true)
}

/// RFC 3339 UTC timestamp of `secs` since the epoch.
pub fn rfc3339_utc(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

pub fn build(opts: &BuildOptions) -> Result<Stats> {
    let started = Instant::now();
    let db = Db::create(&opts.out)?;
    let mut stats = Stats::default();

    // Pass 1: French.
    let mut rev = ReverseIndex::new();
    let fr = for_each_entry(&db, &opts.fr, "fr", opts.limit, |e, st| {
        if classify(&db, "fr", e, st)? {
            french::process(&db, e, &mut rev)?;
        }
        Ok(())
    })?;
    stats.inputs.push(fr);

    // Pass 2: English.
    let ctx = english::Ctx {
        rev: &rev,
        collocates: opts.collocates,
    };
    let en = for_each_entry(&db, &opts.en, "en", opts.limit, |e, st| {
        if classify(&db, "en", e, st)? {
            english::process(&db, e, &ctx)?;
        }
        Ok(())
    })?;
    stats.inputs.push(en);

    stats.stub_forms_resolved = db.resolve_stubs()?;

    // Pass 3: Tatoeba, reading the lexicon from the pack being built.
    if let Some(dir) = &opts.tatoeba_dir {
        stats.tatoeba = Some(tatoeba::run(&db, dir, opts.tatoeba_max_df)?);
    }

    // Slim: drop headwords without any translation row.
    if !opts.full {
        stats.slimmed = Some(db.slim()?);
    }

    // Recordings: reduce each headword's candidates (after slimming, so only
    // kept headwords are processed).
    db.select_audio()?;

    // Metadata.
    for l in [("en", "English", "English"), ("fr", "French", "Français")] {
        db.conn.execute(
            "INSERT INTO languages (code, name, native_name, direction) VALUES (?1, ?2, ?3, 'ltr')",
            [l.0, l.1, l.2],
        )?;
    }
    let sources: Vec<_> = stats
        .inputs
        .iter()
        .map(|i| serde_json::json!({"lang": i.lang, "file": i.file, "bytes": i.bytes}))
        .collect();
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    db.meta("name", &opts.name)?;
    db.meta("schema", &qamus_core::PACK_SCHEMA_VERSION.to_string())?;
    db.meta("version", &opts.version)?;
    db.meta("built_at", &rfc3339_utc(now))?;
    db.meta("coverage", if opts.full { "full" } else { "translated" })?;
    db.meta("sources", &serde_json::to_string(&sources)?)?;
    if opts.tatoeba_dir.is_some() {
        db.meta("license", &format!("{LICENSE}{TATOEBA_LICENSE}"))?;
        db.meta(
            "attribution",
            &format!("{ATTRIBUTION}{TATOEBA_ATTRIBUTION}"),
        )?;
        db.meta("tatoeba_export", &opts.tatoeba_date)?;
    } else {
        db.meta("license", LICENSE)?;
        db.meta("attribution", ATTRIBUTION)?;
    }

    for t in [
        "headwords",
        "form_index",
        "pos_sections",
        "senses",
        "translations",
        "examples",
        "synonyms",
        "audio",
    ] {
        stats.tables.push((t.to_owned(), db.count(t)?));
    }
    stats.origins = db
        .conn
        .prepare("SELECT origin, COUNT(*) FROM translations GROUP BY origin ORDER BY origin")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;

    let audio_rejected = db.audio_rejected.get();
    db.conn.execute_batch("COMMIT")?;
    db.conn.execute_batch("ANALYZE")?;
    db.conn.execute_batch("VACUUM")?;
    drop(db);

    stats.audio_rejected = audio_rejected;
    stats.bytes_in = stats.inputs.iter().map(|i| i.bytes).sum();
    stats.bytes_out = std::fs::metadata(&opts.out)?.len();
    stats.elapsed_secs = started.elapsed().as_secs_f64();
    if stats.inputs.iter().all(|i| i.kept == 0) {
        bail!("no lemma entries found in either input");
    }
    Ok(stats)
}
