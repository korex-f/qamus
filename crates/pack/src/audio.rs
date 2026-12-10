//! Pronunciation recordings: Kaikki `sounds[]` entries that carry Wikimedia
//! Commons audio. Candidates are written per line, then reduced per headword
//! by [`select`] once slimming is done (see `Db::select_audio`).

use crate::kaikki::Sound;
use crate::text::accent_of;

/// Only files served from here are kept; the pack stores the rest of the URL.
pub const BASE: &str = "https://upload.wikimedia.org/wikipedia/commons/";
/// Longest relative path kept.
const MAX_PATH: usize = 300;
/// Files kept per English headword.
pub const MAX_EN: usize = 4;
/// Files kept per French headword.
pub const MAX_FR: usize = 3;

/// One recording of a headword.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cand {
    /// Commons file name (for credit).
    pub file: String,
    /// Paths relative to [`BASE`].
    pub ogg: String,
    pub mp3: String,
    /// `BrE`/`AmE`/`AuE` when mapped (English), else the raw tags.
    pub accents: Vec<String>,
}

/// `url` relative to [`BASE`]; `None` for another prefix, `..`, a query or
/// fragment, backslashes, whitespace or control characters, an empty or
/// over-long path.
pub fn rel_path(url: &str) -> Option<String> {
    let rel = url.strip_prefix(BASE)?;
    let bad = rel.is_empty()
        || rel.len() > MAX_PATH
        || rel.starts_with('/')
        || rel.contains("..")
        || rel.contains(['?', '#', '\\'])
        || rel.chars().any(|c| c.is_control() || c.is_whitespace());
    (!bad).then(|| rel.to_owned())
}

/// English accent of a recording: from the tags, else from the Commons file
/// name prefix (`En-uk-`, `En-us-`, `En-au-`), else the raw tags.
fn en_accents(file: &str, tags: &[String]) -> Vec<String> {
    let mut mapped: Vec<String> = Vec::new();
    for t in tags {
        if let Some(a) = accent_of(t)
            && !mapped.iter().any(|m| m == a)
        {
            mapped.push(a.to_owned());
        }
    }
    if mapped.is_empty() {
        let lower = file.to_ascii_lowercase();
        let by_prefix = [("en-uk-", "BrE"), ("en-us-", "AmE"), ("en-au-", "AuE")]
            .iter()
            .find(|(p, _)| lower.starts_with(p));
        if let Some((_, a)) = by_prefix {
            return vec![(*a).to_owned()];
        }
        return tags.to_vec();
    }
    mapped
}

/// Recordings of one Kaikki line, in order of appearance. Sounds without a
/// file name or with a URL outside [`BASE`] are skipped; the second value
/// counts the rejected ones.
pub fn candidates(lang: &str, sounds: &[Sound]) -> (Vec<Cand>, u64) {
    let mut out = Vec::new();
    let mut rejected = 0;
    for s in sounds {
        let (Some(file), Some(ogg), Some(mp3)) = (
            s.audio.as_deref().map(str::trim).filter(|f| !f.is_empty()),
            s.ogg_url.as_deref(),
            s.mp3_url.as_deref(),
        ) else {
            if s.audio.is_some() || s.ogg_url.is_some() || s.mp3_url.is_some() {
                rejected += 1;
            }
            continue;
        };
        let (Some(ogg), Some(mp3)) = (rel_path(ogg), rel_path(mp3)) else {
            rejected += 1;
            continue;
        };
        let accents = if lang == "en" {
            en_accents(file, &s.tags)
        } else {
            s.tags.clone()
        };
        out.push(Cand {
            file: file.to_owned(),
            ogg,
            mp3,
            accents,
        });
    }
    (out, rejected)
}

/// The recordings kept for one headword, in display order.
///
/// English: files deduplicated by name, then at most one per mapped accent
/// (BrE, AmE, AuE; a file covering several counts for all of them), then files
/// with only raw accent tags, in order of appearance; at most [`MAX_EN`].
/// French: deduplicated, files tagged `France` first, then order of
/// appearance; at most [`MAX_FR`].
pub fn select(lang: &str, cands: Vec<Cand>) -> Vec<Cand> {
    let mut uniq: Vec<Cand> = Vec::new();
    for c in cands {
        if !uniq.iter().any(|u| u.file == c.file) {
            uniq.push(c);
        }
    }
    if lang != "en" {
        // Stable: appearance order is kept within each group.
        uniq.sort_by_key(|c| !c.accents.iter().any(|a| a == "France"));
        uniq.truncate(MAX_FR);
        return uniq;
    }
    const MAPPED: [&str; 3] = ["BrE", "AmE", "AuE"];
    let is_mapped = |c: &Cand| c.accents.iter().any(|a| MAPPED.contains(&a.as_str()));
    let mut out: Vec<Cand> = Vec::new();
    let mut covered: Vec<&str> = Vec::new();
    for want in MAPPED {
        if covered.contains(&want) {
            continue;
        }
        if let Some(c) = uniq
            .iter()
            .find(|c| c.accents.iter().any(|a| a == want) && !out.contains(c))
        {
            out.push(c.clone());
            covered.extend(MAPPED.iter().filter(|m| c.accents.iter().any(|a| a == *m)));
        }
    }
    out.extend(uniq.iter().filter(|c| !is_mapped(c)).cloned());
    out.truncate(MAX_EN);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sound(file: &str, ogg_tail: &str, tags: &[&str]) -> Sound {
        Sound {
            audio: Some(file.into()),
            ogg_url: Some(format!("{BASE}{ogg_tail}")),
            mp3_url: Some(format!("{BASE}transcoded/{ogg_tail}.mp3")),
            tags: tags.iter().map(|t| (*t).to_owned()).collect(),
            ..Sound::default()
        }
    }

    fn cand(file: &str, accents: &[&str]) -> Cand {
        Cand {
            file: file.into(),
            ogg: format!("x/{file}"),
            mp3: format!("y/{file}"),
            accents: accents.iter().map(|a| (*a).to_owned()).collect(),
        }
    }

    fn files(v: &[Cand]) -> Vec<&str> {
        v.iter().map(|c| c.file.as_str()).collect()
    }

    #[test]
    fn urls_are_validated() {
        assert_eq!(
            rel_path("https://upload.wikimedia.org/wikipedia/commons/1/1f/En-uk-a.ogg").as_deref(),
            Some("1/1f/En-uk-a.ogg")
        );
        assert!(rel_path("https://evil.example/wikipedia/commons/1/a.ogg").is_none());
        assert!(rel_path("http://upload.wikimedia.org/wikipedia/commons/1/a.ogg").is_none());
        assert!(rel_path("https://upload.wikimedia.org/wikipedia/commons/../a.ogg").is_none());
        assert!(rel_path("https://upload.wikimedia.org/wikipedia/commons/a.ogg?x=1").is_none());
        assert!(rel_path("https://upload.wikimedia.org/wikipedia/commons/").is_none());
        let long = format!("{BASE}{}", "a".repeat(301));
        assert!(rel_path(&long).is_none());
        let ok = format!("{BASE}{}", "a".repeat(300));
        assert!(rel_path(&ok).is_some());
    }

    #[test]
    fn candidates_map_accents_and_reject_bad_urls() {
        let mut bad = sound("Bad.ogg", "1/Bad.ogg", &[]);
        bad.ogg_url = Some("https://evil.example/Bad.ogg".into());
        let sounds = vec![
            sound("En-uk-a.ogg", "1/En-uk-a.ogg", &["Received-Pronunciation"]),
            sound("En-us-a.ogg", "2/En-us-a.ogg", &["California"]),
            sound("En-au-a.ogg", "3/En-au-a.ogg", &[]),
            sound("En-x-a.ogg", "4/En-x-a.ogg", &["Ireland"]),
            sound("En-t-a.ogg", "5/En-t-a.ogg", &["US", "Texas"]),
            bad,
            Sound {
                ipa: Some("/a/".into()),
                ..Sound::default()
            },
        ];
        let (c, rejected) = candidates("en", &sounds);
        assert_eq!(rejected, 1);
        let acc: Vec<_> = c.iter().map(|c| c.accents.clone()).collect();
        assert_eq!(
            acc,
            [
                vec!["BrE"],
                vec!["AmE"],
                vec!["AuE"],
                vec!["Ireland"],
                vec!["AmE"]
            ]
        );
        assert_eq!(c[0].ogg, "1/En-uk-a.ogg");
        // French keeps the raw tags.
        let (c, _) = candidates("fr", &[sound("LL.wav", "6/LL.wav", &["France", "Lyon"])]);
        assert_eq!(c[0].accents, ["France", "Lyon"]);
    }

    #[test]
    fn english_keeps_one_file_per_mapped_accent_and_at_most_four() {
        let sel = select(
            "en",
            vec![
                cand("irl.ogg", &["Ireland"]),
                cand("us1.ogg", &["AmE"]),
                cand("uk1.ogg", &["BrE"]),
                cand("us2.ogg", &["AmE"]),
                cand("uk1.ogg", &["BrE"]), // duplicate file
                cand("au.ogg", &["AuE"]),
                cand("in.ogg", &["India"]),
                cand("ca.ogg", &["Canada"]),
            ],
        );
        assert_eq!(files(&sel), ["uk1.ogg", "us1.ogg", "au.ogg", "irl.ogg"]);
    }

    #[test]
    fn a_file_covering_both_accents_counts_for_both() {
        let sel = select(
            "en",
            vec![cand("both.ogg", &["BrE", "AmE"]), cand("us.ogg", &["AmE"])],
        );
        assert_eq!(files(&sel), ["both.ogg"]);
    }

    #[test]
    fn french_prefers_france_and_caps_at_three() {
        let sel = select(
            "fr",
            vec![
                cand("q1.wav", &["Québec"]),
                cand("f1.wav", &["France", "Lyon"]),
                cand("f1.wav", &["France"]),
                cand("none.wav", &[]),
                cand("f2.wav", &["France"]),
                cand("f3.wav", &["France"]),
            ],
        );
        assert_eq!(files(&sel), ["f1.wav", "f2.wav", "f3.wav"]);
        let sel = select(
            "fr",
            vec![cand("q1.wav", &["Québec"]), cand("f.wav", &["France"])],
        );
        assert_eq!(files(&sel), ["f.wav", "q1.wav"]);
    }
}
