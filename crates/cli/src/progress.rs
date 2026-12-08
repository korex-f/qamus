//! Progress display for `qamus data install` on stderr.
//!
//! On a terminal one line is rewritten in place (about 10 redraws a second);
//! otherwise plain lines are printed at phase changes, plus a download line
//! about every 10%.

use std::io::{IsTerminal, Write};
use std::time::{Duration, Instant};

use qamus_core::{Phase, Progress};

use crate::render::human_bytes;

const REDRAW: Duration = Duration::from_millis(100);

/// Bytes per second as `54 KB/s` or `1.2 MB/s` (decimal units, as networks
/// are usually quoted).
pub fn human_rate(bytes_per_sec: f64) -> String {
    let r = bytes_per_sec.max(0.0);
    if r >= 1_000_000.0 {
        format!("{:.1} MB/s", r / 1_000_000.0)
    } else if r >= 1_000.0 {
        format!("{:.0} KB/s", r / 1_000.0)
    } else {
        format!("{r:.0} B/s")
    }
}

/// `45s`, `11m 40s`, `2h 05m`.
pub fn human_duration(secs: u64) -> String {
    if secs < 60 {
        format!("{secs}s")
    } else if secs < 3600 {
        format!("{}m {:02}s", secs / 60, secs % 60)
    } else {
        format!("{}h {:02}m", secs / 3600, (secs % 3600) / 60)
    }
}

/// Seconds left at the given rate, `None` when it cannot be estimated.
pub fn eta_secs(done: u64, total: u64, rate: f64) -> Option<u64> {
    (rate > 0.0 && total >= done).then(|| ((total - done) as f64 / rate).ceil() as u64)
}

/// Sizes as `21.3 / 58.7 MiB` (shared unit) or just the amount when the
/// total is unknown.
pub fn human_size(done: u64, total: Option<u64>) -> String {
    let Some(total) = total else {
        return human_bytes(done);
    };
    let t = human_bytes(total);
    match t.split_once(' ') {
        Some((_, unit)) => {
            let d = human_bytes(done);
            // Same unit: print the number once; otherwise show both in full.
            match d.split_once(' ') {
                Some((n, u)) if u == unit => format!("{n} / {t}"),
                _ => format!("{d} / {t}"),
            }
        }
        None => format!("{} / {t}", human_bytes(done)),
    }
}

fn label(phase: Phase, name: &str) -> String {
    match phase {
        Phase::Manifest => "Fetching manifest".to_string(),
        Phase::Download => format!("Downloading {name}"),
        Phase::Decompress => format!("Decompressing {name}"),
        Phase::Validate => format!("Validating {name}"),
    }
}

/// The full status line for a phase.
pub fn format_line(
    phase: Phase,
    name: &str,
    done: u64,
    total: Option<u64>,
    elapsed: Duration,
) -> String {
    let mut line = label(phase, name);
    if matches!(phase, Phase::Manifest | Phase::Validate) {
        return line;
    }
    line.push_str(&format!("  {}", human_size(done, total)));
    if let Some(t) = total.filter(|t| *t > 0) {
        line.push_str(&format!("  {}%", (done.min(t) * 100 / t)));
    }
    if phase == Phase::Download {
        let secs = elapsed.as_secs_f64();
        if secs >= 1.0 && done > 0 {
            let rate = done as f64 / secs;
            line.push_str(&format!("  {}", human_rate(rate)));
            if let Some(eta) = total.and_then(|t| eta_secs(done, t, rate)) {
                line.push_str(&format!("  ETA {}", human_duration(eta)));
            }
        }
    }
    line
}

pub struct ProgressLine {
    tty: bool,
    name: String,
    phase: Option<Phase>,
    started: Instant,
    last_draw: Option<Instant>,
    last_decile: u64,
    dirty: bool,
}

impl ProgressLine {
    pub fn new(name: &str) -> Self {
        Self {
            tty: std::io::stderr().is_terminal(),
            name: name.to_string(),
            phase: None,
            started: Instant::now(),
            last_draw: None,
            last_decile: 0,
            dirty: false,
        }
    }

    pub fn update(&mut self, p: Progress) {
        let now = Instant::now();
        let mut err = std::io::stderr();
        let changed = self.phase != Some(p.phase);
        if changed {
            self.finish();
            self.phase = Some(p.phase);
            self.started = now;
            self.last_draw = None;
            self.last_decile = 0;
        }
        let elapsed = now - self.started;
        let line = format_line(p.phase, &self.name, p.done, p.total, elapsed);
        if self.tty {
            let finished = p.total.is_some_and(|t| p.done >= t);
            let due = self.last_draw.is_none_or(|t| now - t >= REDRAW);
            if due || finished {
                self.last_draw = Some(now);
                let _ = write!(err, "\r\x1b[2K{line}");
                let _ = err.flush();
                self.dirty = true;
            }
        } else {
            let decile = p
                .total
                .filter(|t| *t > 0 && p.phase != Phase::Validate)
                .map_or(0, |t| p.done.min(t) * 10 / t);
            if changed {
                let _ = writeln!(err, "{}", label(p.phase, &self.name));
            }
            if p.phase == Phase::Download && decile > self.last_decile {
                self.last_decile = decile;
                let _ = writeln!(err, "{line}");
            }
        }
    }

    pub fn finish(&mut self) {
        if self.dirty {
            let _ = writeln!(std::io::stderr());
            self.dirty = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rates() {
        assert_eq!(human_rate(0.0), "0 B/s");
        assert_eq!(human_rate(54_300.0), "54 KB/s");
        assert_eq!(human_rate(1_250_000.0), "1.2 MB/s");
    }

    #[test]
    fn durations() {
        assert_eq!(human_duration(5), "5s");
        assert_eq!(human_duration(700), "11m 40s");
        assert_eq!(human_duration(7500), "2h 05m");
    }

    #[test]
    fn eta() {
        assert_eq!(eta_secs(0, 1000, 100.0), Some(10));
        assert_eq!(eta_secs(0, 1000, 0.0), None);
        assert_eq!(eta_secs(1000, 1000, 5.0), Some(0));
    }

    #[test]
    fn sizes() {
        let mib = 1024 * 1024;
        assert_eq!(
            human_size(mib * 213 / 10, Some(mib * 587 / 10)),
            "21.3 / 58.7 MiB"
        );
        assert_eq!(human_size(512, Some(mib)), "512 B / 1.0 MiB");
        assert_eq!(human_size(2048, None), "2.0 KiB");
    }

    #[test]
    fn download_line() {
        let mib = 1024 * 1024;
        let l = format_line(
            Phase::Download,
            "en-fr",
            mib * 213 / 10,
            Some(mib * 587 / 10),
            Duration::from_secs(412),
        );
        assert!(l.starts_with("Downloading en-fr  21.3 / 58.7 MiB  36%  54 KB/s  ETA "));
    }

    #[test]
    fn early_line_has_no_rate() {
        let l = format_line(
            Phase::Download,
            "x",
            10,
            Some(100),
            Duration::from_millis(200),
        );
        assert_eq!(l, "Downloading x  10 / 100 B  10%");
    }

    #[test]
    fn other_phases() {
        let l = format_line(
            Phase::Decompress,
            "x",
            50,
            Some(100),
            Duration::from_secs(9),
        );
        assert_eq!(l, "Decompressing x  50 / 100 B  50%");
        assert_eq!(
            format_line(Phase::Validate, "x", 0, None, Duration::ZERO),
            "Validating x"
        );
    }
}
