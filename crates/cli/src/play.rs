//! Playing a pronunciation recording: pick an audio player on PATH, fetch the
//! file in the format that player handles, run the player. Shared by
//! `qamus <word> --say` and the TUI. The choice of recording and the download
//! live in `qamus-core`; this is only the playback front-end.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use qamus_core::Audio;
use qamus_core::audio::Format;

/// An audio player we know how to call: program, fixed arguments, and the
/// container it can play. The file path is appended as one more argument
/// (never through a shell).
#[derive(Debug, PartialEq, Eq)]
pub struct Player {
    pub program: &'static str,
    pub args: &'static [&'static str],
    pub format: Format,
}

/// Candidates in order of preference. `afplay` (macOS) cannot play Ogg.
pub const PLAYERS: [Player; 5] = [
    Player {
        program: "pw-play",
        args: &[],
        format: Format::Ogg,
    },
    Player {
        program: "paplay",
        args: &[],
        format: Format::Ogg,
    },
    Player {
        program: "mpv",
        args: &["--no-video", "--really-quiet"],
        format: Format::Ogg,
    },
    Player {
        program: "ffplay",
        args: &["-nodisp", "-autoexit", "-loglevel", "quiet"],
        format: Format::Ogg,
    },
    Player {
        program: "afplay",
        args: &[],
        format: Format::Mp3,
    },
];

/// The first player for which `available(program)` holds.
pub fn find_player(available: impl Fn(&str) -> bool) -> Option<&'static Player> {
    PLAYERS.iter().find(|p| available(p.program))
}

/// Whether an executable `program` is in one of the `$PATH` directories.
pub fn on_path(program: &str) -> bool {
    let Some(path) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&path).any(|dir| is_executable(&dir.join(program)))
}

fn is_executable(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    p.metadata()
        .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// The player found on `$PATH`, or an error that lists the supported ones.
pub fn require_player() -> anyhow::Result<&'static Player> {
    find_player(on_path).ok_or_else(|| {
        let names: Vec<&str> = PLAYERS.iter().map(|p| p.program).collect();
        anyhow::anyhow!(
            "no audio player found; install one of: {}",
            names.join(", ")
        )
    })
}

/// Run `player` on `file` and wait for it; its output is discarded.
pub fn run_player(player: &Player, file: &Path) -> anyhow::Result<()> {
    let status = Command::new(player.program)
        .args(player.args)
        .arg(file)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|e| anyhow::anyhow!("cannot run {}: {e}", player.program))?;
    anyhow::ensure!(status.success(), "{} failed ({status})", player.program);
    Ok(())
}

/// Fetch `audio` in the player's format, then play it. The fetcher and the
/// runner are parameters so tests need neither network nor sound.
pub fn play_with(
    audio: &Audio,
    player: &Player,
    fetch: impl FnOnce(&Audio, Format) -> Result<PathBuf, qamus_core::Error>,
    run: impl FnOnce(&Player, &Path) -> anyhow::Result<()>,
) -> anyhow::Result<()> {
    let file = fetch(audio, player.format)?;
    run(player, &file)
}

/// The real thing: download into the cache (cache only when `offline`), play.
pub fn play(audio: &Audio, player: &Player, offline: bool) -> anyhow::Result<()> {
    play_with(
        audio,
        player,
        |a, f| qamus_core::audio::fetch(a, f, false, offline),
        run_player,
    )
}

/// Download `audio` in `player`'s format into the cache (cache only when
/// `offline`) and return the file.
pub fn fetch(audio: &Audio, player: &Player, offline: bool) -> anyhow::Result<PathBuf> {
    Ok(qamus_core::audio::fetch(
        audio,
        player.format,
        false,
        offline,
    )?)
}

/// `♪ dictionary (BrE) — En-uk-dictionary.ogg, Wikimedia Commons (url)`
pub fn credit_line(headword: &str, audio: &Audio) -> String {
    let accents = if audio.accents.is_empty() {
        String::new()
    } else {
        format!(" ({})", audio.accents.join(", "))
    };
    format!(
        "{} {headword}{accents} — {}, Wikimedia Commons ({})",
        crate::render::SPEAKER,
        audio.file,
        audio.credit_url
    )
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use super::*;

    fn rec() -> Audio {
        Audio::new(
            "En-uk-run.ogg".into(),
            "a/En-uk-run.ogg",
            "t/En-uk-run.ogg.mp3",
            vec!["BrE".into()],
        )
        .unwrap()
    }

    #[test]
    fn first_available_player_wins_in_order() {
        let only = |names: &'static [&'static str]| move |p: &str| names.contains(&p);
        assert_eq!(
            find_player(only(&["mpv", "ffplay", "paplay"]))
                .unwrap()
                .program,
            "paplay"
        );
        assert_eq!(
            find_player(only(&["pw-play", "paplay"])).unwrap().program,
            "pw-play"
        );
        let mpv = find_player(only(&["mpv"])).unwrap();
        assert_eq!(mpv.args, ["--no-video", "--really-quiet"]);
        let ff = find_player(only(&["ffplay"])).unwrap();
        assert_eq!(ff.args, ["-nodisp", "-autoexit", "-loglevel", "quiet"]);
        assert!(find_player(|_| false).is_none());
    }

    #[test]
    fn afplay_gets_mp3_the_others_ogg() {
        let af = find_player(|p| p == "afplay").unwrap();
        assert_eq!(af.format, Format::Mp3);
        for p in PLAYERS.iter().filter(|p| p.program != "afplay") {
            assert_eq!(p.format, Format::Ogg, "{}", p.program);
        }
    }

    #[test]
    fn the_fetcher_gets_the_players_format_and_the_runner_the_file() {
        let asked = RefCell::new(None);
        let ran = Cell::new(false);
        let af = find_player(|p| p == "afplay").unwrap();
        play_with(
            &rec(),
            af,
            |a, f| {
                *asked.borrow_mut() = Some((a.file.clone(), f));
                Ok(PathBuf::from("/cache/x.mp3"))
            },
            |p, file| {
                assert_eq!(p.program, "afplay");
                assert_eq!(file, Path::new("/cache/x.mp3"));
                ran.set(true);
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(
            asked.into_inner(),
            Some(("En-uk-run.ogg".to_owned(), Format::Mp3))
        );
        assert!(ran.get());
    }

    #[test]
    fn a_fetch_error_stops_before_the_player() {
        let pw = find_player(|p| p == "pw-play").unwrap();
        let err = play_with(
            &rec(),
            pw,
            |_, _| Err(qamus_core::Error::Audio("boom".into())),
            |_, _| panic!("must not run"),
        )
        .unwrap_err();
        assert!(err.to_string().contains("boom"));
    }

    #[test]
    fn the_credit_line_names_file_and_commons_page() {
        let l = credit_line("run", &rec());
        assert_eq!(
            l,
            "♪ run (BrE) — En-uk-run.ogg, Wikimedia Commons \
             (https://commons.wikimedia.org/wiki/File:En-uk-run.ogg)"
        );
    }

    #[test]
    fn a_missing_program_is_not_on_path() {
        assert!(!on_path("qamus-no-such-player-xyz"));
    }
}
