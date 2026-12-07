//! Output decisions: colour, pager, and writing the final text.

use std::io::{self, IsTerminal, Write};
use std::process::{Command, Stdio};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ColorWhen {
    Auto,
    Always,
    Never,
}

/// Whether the output carries ANSI styles. `--color never|always` win;
/// `auto` means "stdout is a terminal and NO_COLOR is unset/empty and TERM
/// is not dumb".
pub fn use_color(when: ColorWhen, is_tty: bool, no_color: bool, term_dumb: bool) -> bool {
    match when {
        ColorWhen::Always => true,
        ColorWhen::Never => false,
        ColorWhen::Auto => is_tty && !no_color && !term_dumb,
    }
}

/// Page only for interactive human output.
pub fn should_page(is_tty: bool, no_pager: bool, json: bool) -> bool {
    is_tty && !no_pager && !json
}

/// Split `$PAGER` into program and arguments; unset or blank means
/// `less -FRX` (`-F` quits when the text fits one screen).
pub fn pager_command(env: Option<&str>) -> Vec<String> {
    let parts: Vec<String> = env
        .map(|s| s.split_whitespace().map(str::to_owned).collect())
        .unwrap_or_default();
    if parts.is_empty() {
        vec!["less".into(), "-FRX".into()]
    } else {
        parts
    }
}

/// Decide colour for stdout from the environment.
pub fn color_for_stdout(when: ColorWhen) -> bool {
    let no_color = std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty());
    let dumb = std::env::var("TERM").is_ok_and(|t| t == "dumb");
    use_color(when, io::stdout().is_terminal(), no_color, dumb)
}

/// Strip ANSI styles unless `color`.
pub fn finish(text: String, color: bool) -> String {
    if color {
        text
    } else {
        anstream::adapter::strip_str(&text).to_string()
    }
}

/// Write `text` to stdout, through the pager when `page`. A pager that
/// cannot be started falls back to direct output; a pager that exits early
/// (broken pipe) is not an error.
pub fn emit(text: &str, page: bool) -> io::Result<()> {
    if page && page_through(text) {
        return Ok(());
    }
    let mut out = io::stdout().lock();
    out.write_all(text.as_bytes())?;
    out.flush()
}

/// `true` when the pager took the text.
fn page_through(text: &str) -> bool {
    let env = std::env::var("PAGER").ok();
    let cmd = pager_command(env.as_deref());
    let mut command = Command::new(&cmd[0]);
    command.args(&cmd[1..]).stdin(Stdio::piped());
    if cmd[0] == "less" || cmd[0].ends_with("/less") {
        // Keep colours, exit on one screen, no screen clearing.
        if std::env::var_os("LESS").is_none() {
            command.env("LESS", "FRX");
        }
    }
    let Ok(mut child) = command.spawn() else {
        return false;
    };
    if let Some(mut stdin) = child.stdin.take() {
        // BrokenPipe: the user quit the pager early.
        let _ = stdin.write_all(text.as_bytes());
    }
    let _ = child.wait();
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colour_decision() {
        use ColorWhen::*;
        assert!(use_color(Auto, true, false, false));
        assert!(!use_color(Auto, false, false, false));
        assert!(!use_color(Auto, true, true, false));
        assert!(!use_color(Auto, true, false, true));
        assert!(use_color(Always, false, true, true));
        assert!(!use_color(Never, true, false, false));
    }

    #[test]
    fn pager_decision() {
        assert!(should_page(true, false, false));
        assert!(!should_page(false, false, false));
        assert!(!should_page(true, true, false));
        assert!(!should_page(true, false, true));
    }

    #[test]
    fn pager_command_parsing() {
        assert_eq!(pager_command(None), ["less", "-FRX"]);
        assert_eq!(pager_command(Some("  ")), ["less", "-FRX"]);
        assert_eq!(pager_command(Some("bat -p")), ["bat", "-p"]);
    }

    #[test]
    fn finish_strips_when_plain() {
        let s = "\x1b[1mrun\x1b[0m".to_string();
        assert_eq!(finish(s.clone(), false), "run");
        assert_eq!(finish(s.clone(), true), s);
    }
}
