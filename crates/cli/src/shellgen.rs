//! Shell completions and the man page, generated from the real clap command.
//!
//! `--fr`/`--en` are rewritten to `--to <code>` before clap sees them (see
//! `normalize_args`), and the lookup options live on the hidden `lookup`
//! subcommand. So the generated command is a *documentation* variant: the root
//! also lists the lookup options and one flag per built-in language. It is
//! never used for parsing, so `--to` still accepts any code a pack adds.

use std::io::Write;

use clap::builder::PossibleValuesParser;
use clap::{Arg, ArgAction, Command, CommandFactory};
use qamus_core::{builtin_langs, lang_name};

use crate::Cli;

/// The command as completions and the man page should see it.
pub fn docs_command(completion: bool) -> Command {
    let mut cmd = Cli::command();
    let lookup = cmd
        .find_subcommand("lookup")
        .expect("lookup subcommand exists")
        .clone();
    let codes: Vec<&'static str> = builtin_langs()
        .iter()
        .map(|c| &*c.to_string().leak())
        .collect();
    for arg in lookup.get_arguments().filter(|a| !a.is_positional()) {
        let arg = arg.clone();
        cmd = cmd.arg(if completion && arg.get_id() == "to" {
            // Completion hint only; parsing goes through the real `Cli`.
            arg.value_parser(PossibleValuesParser::new(codes.clone()))
        } else {
            arg
        });
    }
    for lang in builtin_langs() {
        // Leaked once: clap wants 'static names, and this runs once per process.
        let code: &'static str = lang.to_string().leak();
        let name = lang_name(&lang).unwrap_or("this language");
        cmd = cmd.arg(
            Arg::new(code)
                .long(code)
                .action(ArgAction::SetTrue)
                .help(format!("Full entry into {name} (same as `--to {code}`)")),
        );
    }
    cmd.arg(
        Arg::new("word")
            .value_name("WORD")
            .help("Word or phrase to look up (qamus <word>)"),
    )
}

pub fn completion_script(shell: clap_complete::Shell) -> Vec<u8> {
    let mut cmd = docs_command(true);
    let mut buf = Vec::new();
    clap_complete::generate(shell, &mut cmd, "qamus", &mut buf);
    buf
}

/// Examples and exit status, in roff (clap_mangen would reflow `after_help`).
const MAN_EXAMPLES: &str = r#".SH EXAMPLES
.nf
qamus run                  \fRoverview: definition, synonyms, translation\fR
qamus run \-\-fr             \fRfull English to French entry (\-\-en, \-\-<code>)\fR
qamus courir \-\-en          \fRFrench to English\fR
qamus run \-\-def            \fRfull monolingual definition\fR
qamus course \-l fr         \fRonly the French headword\fR
qamus run \-\-json           \fRstable JSON for scripts (schema 2)\fR
qamus data install en\-fr   \fRdownload the offline data pack\fR
qamus \-\-about              \fRlicences, data credits, paths\fR
.fi
.SH "EXIT STATUS"
0 found, 1 not found, 2 error.
.SH FILES
.TP
\fI$XDG_DATA_HOME/qamus/packs/\fR
Installed data packs (default \fI~/.local/share/qamus/packs/\fR).
.TP
\fI$XDG_CACHE_HOME/qamus/cache.sqlite3\fR
Cache of online Wiktionary definitions.
"#;

pub fn manpage_roff() -> std::io::Result<Vec<u8>> {
    let mut buf = Vec::new();
    clap_mangen::Man::new(docs_command(false).after_help(None::<&str>)).render(&mut buf)?;
    let mut text = String::from_utf8_lossy(&buf).into_owned();
    // Only the top-level page is generated: point subcommands at plain text.
    for sub in ["data", "cache", "completions", "help"] {
        text = text.replace(&format!("qamus\\-{sub}(1)"), &format!("qamus {sub}"));
    }
    if let Some(at) = text.find(".SH VERSION") {
        text.insert_str(at, MAN_EXAMPLES);
    } else {
        text.push_str(MAN_EXAMPLES);
    }
    Ok(text.into_bytes())
}

pub fn completions(shell: clap_complete::Shell) -> anyhow::Result<u8> {
    std::io::stdout().write_all(&completion_script(shell))?;
    Ok(crate::FOUND)
}

pub fn manpage() -> anyhow::Result<u8> {
    std::io::stdout().write_all(&manpage_roff()?)?;
    Ok(crate::FOUND)
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap_complete::Shell;

    #[test]
    fn every_shell_generates() {
        for shell in [
            Shell::Bash,
            Shell::Zsh,
            Shell::Fish,
            Shell::Elvish,
            Shell::PowerShell,
        ] {
            let s = String::from_utf8(completion_script(shell)).unwrap();
            assert!(s.contains("qamus"), "{shell}");
        }
    }

    #[test]
    fn bash_completes_flags_and_subcommands() {
        let s = String::from_utf8(completion_script(Shell::Bash)).unwrap();
        for needle in ["--def", "data", "--json", "--fr", "--en", "completions"] {
            assert!(s.contains(needle), "{needle}");
        }
    }

    #[test]
    fn to_stays_open_for_pack_languages() {
        use clap::Parser;
        let cli = Cli::try_parse_from(["qamus", "lookup", "word", "--to", "de"]);
        assert!(cli.is_ok());
    }

    #[test]
    fn manpage_has_header_and_flags() {
        let s = String::from_utf8(manpage_roff().unwrap()).unwrap();
        assert!(s.contains(".TH"));
        assert!(s.contains("json"));
        assert!(s.contains("data install en\\-fr"));
        assert!(s.contains(".SH EXAMPLES"));
    }
}
