//! `qamus`: command-line front-end. Parses arguments, calls qamus-core,
//! renders. No lookup logic lives here.

mod out;
mod play;
mod progress;
mod render;
mod shellgen;
#[cfg(feature = "tui")]
mod tui;
mod wrap;

use std::ffi::OsString;
use std::io::{IsTerminal, Write};
use std::process::ExitCode;

use anyhow::Context;
use clap::{Args, CommandFactory, Parser, Subcommand, ValueEnum};
use out::{ColorWhen, StyleWhen};
use qamus_core::{
    Cache, Dictionary, Error, InstallSource, JSON_SCHEMA_VERSION, LangCode, Pack, SourceError,
    WiktionarySource, default_langs, known_langs, paths,
};
use render::Renderer;
use serde::Serialize;

const EXAMPLES: &str = "\
Examples:
  qamus run                     overview: definition, synonyms, translation
  qamus run --fr                full English → French entry (--en, --<code>)
  qamus courir --en             French → English
  qamus run --def               full monolingual definition
  qamus course -l fr            only the French headword
  qamus run --json              stable JSON for scripts (schema 2)
  qamus run --offline           packs only, never the network
  qamus tui                     full-screen search (also bare `qamus` on a terminal)
  qamus suggest hou             prefix completions (word<TAB>lang)
  echo run | qamus --stdin      word from stdin (nothing in argv)
  qamus data install en-fr      download the offline data pack
  qamus --about                 licences, data credits, paths

Exit status: 0 found, 1 not found, 2 error.";

const LONG_ABOUT: &str = "\
English–French contextual bilingual dictionary for the terminal. Entries \
follow the Oxford-Hachette layout: numbered senses, sense indicators, \
gender, register labels and examples with translations.

qamus <word> prints an overview (definition, synonyms, translation). \
--fr or --en (or --<code> for any installed language) prints the full \
bilingual entry into that language, --def the full monolingual definition, \
and --json a stable JSON document for scripts. The language of the headword \
is detected automatically; restrict it with -l.

Translations and examples come from an offline data pack built from Wiktionary \
(via Kaikki) and Tatoeba. Install it once with qamus data install en-fr. \
Without a pack, definitions are fetched from Wiktionary and cached locally.

On a terminal the output goes through $PAGER (default less -FRX; \
--no-pager disables it). Colour follows --color and respects NO_COLOR.

Data credits and licences: qamus --about.";

#[derive(Parser)]
#[command(
    name = "qamus",
    version,
    about = "English–French dictionary for the terminal",
    long_about = LONG_ABOUT,
    after_help = EXAMPLES
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,

    /// Show version, licences, installed data and credits.
    #[arg(long)]
    about: bool,

    #[command(flatten)]
    global: GlobalArgs,
}

#[derive(Args)]
struct GlobalArgs {
    /// When to use colors (NO_COLOR is respected with `auto`).
    #[arg(long, value_enum, default_value_t = ColorArg::Auto, global = true)]
    color: ColorArg,

    /// Layout: `full` draws a bat-style frame, `plain` is the unframed text
    /// for scripts, `auto` picks full on a terminal and plain when piped.
    /// Defaults to $QAMUS_STYLE, else auto.
    #[arg(long, value_enum, global = true)]
    style: Option<StyleArg>,

    /// Never pipe the output through a pager.
    #[arg(long, global = true)]
    no_pager: bool,
}

#[derive(Clone, Copy, ValueEnum)]
enum ColorArg {
    Auto,
    Always,
    Never,
}

impl From<ColorArg> for ColorWhen {
    fn from(c: ColorArg) -> Self {
        match c {
            ColorArg::Auto => ColorWhen::Auto,
            ColorArg::Always => ColorWhen::Always,
            ColorArg::Never => ColorWhen::Never,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum StyleArg {
    Auto,
    Full,
    Plain,
}

impl From<StyleArg> for StyleWhen {
    fn from(s: StyleArg) -> Self {
        match s {
            StyleArg::Auto => StyleWhen::Auto,
            StyleArg::Full => StyleWhen::Full,
            StyleArg::Plain => StyleWhen::Plain,
        }
    }
}

/// `--style`, else `$QAMUS_STYLE` (an unknown value is ignored), else auto.
fn resolve_style(flag: Option<StyleArg>, env: Option<&str>) -> StyleWhen {
    flag.map(StyleWhen::from)
        .or_else(|| env.and_then(StyleWhen::parse))
        .unwrap_or(StyleWhen::Auto)
}

#[derive(Subcommand)]
enum Command {
    /// Look up a word (the default: `qamus <word>`).
    #[command(hide = true)]
    Lookup(LookupArgs),
    /// Install, list or remove offline data packs.
    Data {
        #[command(subcommand)]
        action: DataAction,
    },
    /// Inspect or clear the local online cache.
    Cache {
        #[command(subcommand)]
        action: CacheAction,
    },
    /// Prefix completions from the installed packs (fast, offline).
    Suggest(SuggestArgs),
    /// Full-screen dictionary: live suggestions, entries and history
    /// (offline packs only). Also what bare `qamus` opens on a terminal.
    #[cfg(feature = "tui")]
    Tui(TuiArgs),
    /// Print a shell completion script to stdout.
    Completions {
        /// Shell to generate the script for.
        shell: clap_complete::Shell,
    },
    /// Print the man page (roff) to stdout.
    #[command(hide = true)]
    Manpage,
}

#[derive(Args, Default)]
struct LookupArgs {
    /// Word or phrase to look up.
    #[arg(
        value_name = "WORD",
        required_unless_present = "stdin",
        conflicts_with = "stdin"
    )]
    words: Vec<String>,

    /// Read the word from standard input (first line, at most 4096 bytes)
    /// instead of the arguments, so the text never shows in `ps`.
    #[arg(long)]
    stdin: bool,

    /// Full bilingual entry into this language (`--fr`, `--en`, `--<code>`
    /// are shorthands).
    #[arg(long, value_name = "CODE", conflicts_with = "def")]
    to: Option<LangCode>,

    /// Full monolingual definition (offline pack, else Wiktionary online).
    #[arg(long)]
    def: bool,

    /// Restrict the source language of the headword.
    #[arg(short, long = "lang", value_name = "CODE")]
    lang: Option<LangCode>,

    /// Print the stable JSON contract (schema 2) instead of formatted text.
    #[arg(long)]
    json: bool,

    /// Ignore the online cache and refetch (online definitions only).
    #[arg(long)]
    refresh: bool,

    /// Play the word's pronunciation (a Wikimedia Commons recording,
    /// downloaded on demand and cached) instead of printing the entry.
    #[arg(long, conflicts_with_all = ["json", "def", "to"])]
    say: bool,

    /// With --say: prefer this accent (BrE, AmE, ...), case-insensitive.
    #[arg(long, value_name = "ACCENT", requires = "say")]
    accent: Option<String>,

    /// Never use the network: packs only, a word they lack is not found
    /// (also on when $QAMUS_OFFLINE is 1 or true).
    #[arg(long)]
    offline: bool,
}

#[derive(Args)]
struct SuggestArgs {
    /// Typed prefix (case and diacritics are ignored).
    #[arg(value_name = "PREFIX", conflicts_with = "stdin")]
    prefix: Vec<String>,

    /// Read the prefix from standard input (first line, at most 4096 bytes)
    /// instead of the arguments, so the text never shows in `ps`.
    #[arg(long)]
    stdin: bool,

    /// Most suggestions to print (1 to 50).
    #[arg(long, default_value_t = 10, value_name = "N")]
    limit: usize,

    /// Restrict the language of the headwords.
    #[arg(short, long = "lang", value_name = "CODE")]
    lang: Option<LangCode>,

    /// Print JSON (schema 2) instead of `word<TAB>lang` lines.
    #[arg(long)]
    json: bool,
}

#[cfg(feature = "tui")]
#[derive(Args)]
struct TuiArgs {
    /// Do not record (or show) lookups in the history file.
    #[arg(long)]
    no_history: bool,
}

#[derive(Subcommand)]
enum DataAction {
    /// Download and install a data pack.
    Install {
        /// Pack name, e.g. `en-fr`.
        name: String,
        /// A local path or URL of a `.sqlite.zst` instead of the release manifest.
        #[arg(long, value_name = "PATH|URL")]
        from: Option<String>,
    },
    /// List installed packs.
    List {
        #[arg(long)]
        json: bool,
    },
    /// Delete an installed pack.
    Remove { name: String },
}

#[derive(Subcommand)]
enum CacheAction {
    /// Show cache location, size and contents.
    Stats {
        #[arg(long)]
        json: bool,
    },
    /// Delete all cached online data (installed packs are kept).
    Clear,
}

/// Names and aliases of every subcommand, plus clap's built-in `help`.
fn subcommand_names() -> Vec<String> {
    let mut names = vec!["help".to_string()];
    for sub in Cli::command().get_subcommands() {
        names.push(sub.get_name().to_string());
        names.extend(sub.get_all_aliases().map(str::to_string));
    }
    names
}

/// `--xx` that could be a language flag (a valid code that is no real flag).
fn language_flag(arg: &str) -> Option<&str> {
    const RESERVED: [&str; 2] = ["def", "to"];
    let code = arg.strip_prefix("--")?;
    (!RESERVED.contains(&code) && code.parse::<LangCode>().is_ok()).then_some(code)
}

fn normalized_env_args() -> Vec<OsString> {
    let mut args = std::env::args_os();
    let mut out: Vec<OsString> = args.next().into_iter().collect();
    let rest: Vec<OsString> = args.collect();
    // Only touch the packs when something looks like a language flag.
    let langs: Vec<String> = if rest
        .iter()
        .any(|a| a.to_str().and_then(language_flag).is_some())
    {
        known_langs().iter().map(|l| l.to_string()).collect()
    } else {
        Vec::new()
    };
    out.extend(normalize_args(rest, &subcommand_names(), &langs));
    out
}

/// Pre-pass over the arguments (`args` excludes the program name):
///
/// 1. `--<code>` becomes `--to <code>` when `<code>` is in `langs` (the
///    languages of the installed packs, or the built-in table). Unknown
///    codes are left for clap to reject. Nothing after `--` is touched.
/// 2. `qamus <word>` becomes `qamus lookup <word>` regardless of where
///    global flags sit: the first argument that is not a global flag (or its
///    value) decides; if it is no subcommand, help, version or `--about`,
///    `lookup` is inserted before it.
fn normalize_args(args: Vec<OsString>, subcommands: &[String], langs: &[String]) -> Vec<OsString> {
    let mut rewritten: Vec<OsString> = Vec::with_capacity(args.len() + 1);
    let mut literal = false;
    for a in args {
        let lang = a.to_str().and_then(language_flag);
        match lang {
            Some(code) if !literal && langs.iter().any(|l| l == code) => {
                rewritten.push(OsString::from("--to"));
                rewritten.push(OsString::from(code));
            }
            _ => {
                literal |= a == "--";
                rewritten.push(a);
            }
        }
    }
    let mut args = rewritten;
    let mut i = 0;
    while i < args.len() {
        let a = args[i].to_string_lossy();
        if a == "--color" || a == "--style" {
            i += 2;
        } else if a.starts_with("--color=") || a.starts_with("--style=") || a == "--no-pager" {
            i += 1;
        } else {
            let known = matches!(&*a, "-h" | "--help" | "-V" | "--version" | "--about")
                || subcommands.iter().any(|s| s.as_str() == &*a);
            if !known {
                args.insert(i, OsString::from("lookup"));
            }
            return args;
        }
    }
    args
}

const FOUND: u8 = 0;
const NOT_FOUND: u8 = 1;
const FAILURE: u8 = 2;

/// Output settings shared by every command.
#[derive(Clone, Copy)]
struct Output {
    color: ColorWhen,
    style: StyleWhen,
    no_pager: bool,
    json: bool,
}

impl Output {
    /// Whether text entries are drawn in the frame.
    fn framed(&self) -> bool {
        !self.json && out::use_frame(self.style, std::io::stdout().is_terminal())
    }

    /// A renderer for the chosen layout. The width is decided here, before
    /// any pager starts, so it is the real terminal's.
    fn renderer(&self, langs: Vec<qamus_core::LanguageInfo>) -> Renderer {
        let r = Renderer::new(langs);
        if self.framed() {
            r.with_frame(out::terminal_width())
        } else {
            r
        }
    }

    /// Render-then-write: decide colour, strip when plain, page if wanted.
    fn print(&self, text: String) -> anyhow::Result<()> {
        let color = out::color_for_stdout(self.color);
        let page = out::should_page(std::io::stdout().is_terminal(), self.no_pager, self.json);
        out::emit(&out::finish(text, color), page)?;
        Ok(())
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse_from(normalized_env_args());
    let color: ColorWhen = cli.global.color.into();
    match color {
        ColorWhen::Auto => {}
        ColorWhen::Always => anstream::ColorChoice::Always.write_global(),
        ColorWhen::Never => anstream::ColorChoice::Never.write_global(),
    }
    let mut output = Output {
        color,
        style: resolve_style(
            cli.global.style,
            std::env::var("QAMUS_STYLE").ok().as_deref(),
        ),
        no_pager: cli.global.no_pager,
        json: false,
    };

    let result = if cli.about {
        about(&output)
    } else {
        match cli.command {
            Some(Command::Lookup(args)) => {
                output.json = args.json;
                lookup(args, &output)
            }
            Some(Command::Suggest(args)) => {
                output.json = args.json;
                suggest(args, &output)
            }
            #[cfg(feature = "tui")]
            Some(Command::Tui(args)) => run_tui(!args.no_history, color),
            Some(Command::Data { action }) => data(action, &mut output),
            Some(Command::Cache { action }) => cache(action, &output),
            Some(Command::Completions { shell }) => shellgen::completions(shell),
            Some(Command::Manpage) => shellgen::manpage(),
            None => match bare_action(
                std::io::stdin().is_terminal(),
                std::io::stdout().is_terminal(),
                cfg!(feature = "tui"),
            ) {
                #[cfg(feature = "tui")]
                BareAction::Tui => run_tui(true, color),
                _ => {
                    let _ = Cli::command().print_help();
                    return ExitCode::from(FAILURE);
                }
            },
        }
    };

    match result {
        Ok(code) => ExitCode::from(code),
        // `qamus run | head`: the reader went away; not an error.
        Err(err) if is_broken_pipe(&err) => ExitCode::from(FOUND),
        Err(err) => {
            if output.json {
                print_json_error(&err);
            } else {
                let _ = writeln!(anstream::stderr(), "{}", render::error(&err));
            }
            ExitCode::from(FAILURE)
        }
    }
}

/// What bare `qamus` (no arguments) does.
#[derive(Debug, PartialEq, Eq)]
enum BareAction {
    Tui,
    Help,
}

/// The TUI opens only when both stdin and stdout are terminals (and the
/// build has it); otherwise bare `qamus` prints the help, as before.
fn bare_action(stdin_tty: bool, stdout_tty: bool, tui_built: bool) -> BareAction {
    if tui_built && stdin_tty && stdout_tty {
        BareAction::Tui
    } else {
        BareAction::Help
    }
}

#[cfg(feature = "tui")]
fn run_tui(history: bool, color: ColorWhen) -> anyhow::Result<u8> {
    let no_color = std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty());
    let dumb = std::env::var("TERM").is_ok_and(|t| t == "dumb");
    tui::run(tui::Options {
        history,
        color: out::use_color(color, true, no_color, dumb),
    })?;
    Ok(FOUND)
}

fn is_broken_pipe(err: &anyhow::Error) -> bool {
    err.chain().any(|e| {
        e.downcast_ref::<std::io::Error>()
            .is_some_and(|io| io.kind() == std::io::ErrorKind::BrokenPipe)
    })
}

/// `--offline`, else `$QAMUS_OFFLINE` ("1" or "true" is on).
fn resolve_offline(flag: bool, env: Option<&str>) -> bool {
    flag || env.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true"))
}

fn open_dictionary(
    lang: Option<&LangCode>,
    refresh: bool,
    offline: bool,
) -> anyhow::Result<Dictionary> {
    let cache = Cache::open_default().context("opening the cache")?;
    let langs = lang.map_or_else(default_langs, |l| vec![l.clone()]);
    Ok(
        Dictionary::new(cache, vec![Box::new(WiktionarySource::new(langs))])
            .with_packs(Pack::open_all().context("opening the installed data packs")?)
            .with_refresh(refresh)
            .offline(offline),
    )
}

/// Most bytes `--stdin` accepts.
const STDIN_MAX: usize = 4096;

/// The query from a reader: at most `STDIN_MAX` bytes of UTF-8, the text up
/// to the first CR or LF, trimmed. May be empty.
fn read_query(mut input: impl std::io::Read) -> anyhow::Result<String> {
    use std::io::Read as _;
    let mut buf = Vec::new();
    input
        .by_ref()
        .take(STDIN_MAX as u64 + 1)
        .read_to_end(&mut buf)
        .context("reading standard input")?;
    if buf.len() > STDIN_MAX {
        anyhow::bail!("input too long (at most {STDIN_MAX} bytes)");
    }
    let text = String::from_utf8(buf).map_err(|_| anyhow::anyhow!("input is not valid UTF-8"))?;
    let line = text.split(['\r', '\n']).next().unwrap_or_default();
    Ok(line.trim().to_string())
}

fn lookup(args: LookupArgs, output: &Output) -> anyhow::Result<u8> {
    let query = if args.stdin {
        let q = read_query(std::io::stdin().lock())?;
        if q.is_empty() {
            anyhow::bail!("no word given on standard input");
        }
        q
    } else {
        args.words.join(" ")
    };
    let offline = resolve_offline(args.offline, std::env::var("QAMUS_OFFLINE").ok().as_deref());
    let mut dict = open_dictionary(args.lang.as_ref(), args.refresh, offline)?;
    let mut langs = Vec::new();
    for p in dict.packs() {
        langs.extend(p.languages()?);
    }
    let r = output.renderer(langs);
    let lang = args.lang;
    if args.say {
        return say(
            &dict,
            &query,
            lang.as_ref(),
            args.accent.as_deref(),
            offline,
            output,
            &r,
        );
    }

    let result = if let Some(to) = args.to {
        dict.bilingual(&query, &to, lang.as_ref())
            .map(|found| found.map(Shown::Bilingual))
    } else if args.def {
        dict.definition(&query, lang.clone())
            .map(|f| f.map(Shown::Definition))
    } else {
        dict.overview(&query, lang.as_ref())
            .map(|f| f.map(Shown::Overview))
    };
    let ctx = Ctx::new(&dict, lang.as_ref(), &query);
    match result {
        Ok(found) => show(found, &ctx, output, |s| s.render(&r), &r),
        Err(e) => {
            // The online fallback failed (offline, rate limited): the packs
            // can still offer close spellings, shown before the error.
            if matches!(e, Error::Source(_))
                && !output.json
                && let Some(line) = r.did_you_mean(&ctx.did_you_mean())
            {
                writeln!(anstream::stderr(), "{line}")?;
            }
            Err(e.into())
        }
    }
}

/// `--say`: play the recording of `query` (stderr names the file and its
/// Commons page). Exit 1 when the word, or a recording of it, is not found.
fn say(
    dict: &Dictionary,
    query: &str,
    lang: Option<&LangCode>,
    accent: Option<&str>,
    offline: bool,
    output: &Output,
    r: &Renderer,
) -> anyhow::Result<u8> {
    let Some((word, _, audio)) = dict.audio(query, lang, accent)? else {
        let ctx = Ctx::new(dict, lang, query);
        if dict.in_packs(query, lang)? {
            writeln!(anstream::stderr(), "{}", r.no_recording(query))?;
            return Ok(NOT_FOUND);
        }
        return show::<Shown>(None, &ctx, output, |s| s.render(r), r);
    };
    let player = play::require_player()?;
    // The credit line appears only once the recording is there to play.
    let file = play::fetch(&audio, player, offline)?;
    writeln!(anstream::stderr(), "{}", play::credit_line(&word, &audio))?;
    play::run_player(player, &file)?;
    Ok(FOUND)
}

/// The three entry kinds a lookup can show.
enum Shown {
    Bilingual(qamus_core::BilingualEntry),
    Definition(qamus_core::DefinitionEntry),
    Overview(qamus_core::Overview),
}

impl Shown {
    fn render(&self, r: &Renderer) -> String {
        match self {
            Shown::Bilingual(e) => r.bilingual(e),
            Shown::Definition(e) => r.definition(e),
            Shown::Overview(e) => r.overview(e),
        }
    }
}

impl Serialize for Shown {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Shown::Bilingual(e) => e.serialize(s),
            Shown::Definition(e) => e.serialize(s),
            Shown::Overview(e) => e.serialize(s),
        }
    }
}

fn suggest(args: SuggestArgs, output: &Output) -> anyhow::Result<u8> {
    let prefix = if args.stdin {
        read_query(std::io::stdin().lock())?
    } else {
        args.prefix.join(" ")
    };
    let dict = Dictionary::new(Cache::open_in_memory()?, Vec::new())
        .with_packs(Pack::open_all().context("opening the installed data packs")?);
    let found = dict.suggest(&prefix, args.lang.as_ref(), args.limit)?;
    if args.json {
        let doc = serde_json::json!({
            "schema": JSON_SCHEMA_VERSION, "query": prefix, "suggestions": found,
        });
        output.print(format!("{}\n", serde_json::to_string_pretty(&doc)?))?;
    } else {
        let mut text = String::new();
        for s in &found {
            text.push_str(&format!("{}\t{}\n", s.word, s.lang));
        }
        output.print(text)?;
    }
    Ok(FOUND)
}

/// What the not-found outcome needs: the query and the (core) close spellings.
struct Ctx<'a> {
    dict: &'a Dictionary,
    lang: Option<&'a LangCode>,
    query: &'a str,
}

impl<'a> Ctx<'a> {
    fn new(dict: &'a Dictionary, lang: Option<&'a LangCode>, query: &'a str) -> Self {
        Ctx { dict, lang, query }
    }

    /// Closest spellings from the installed packs; none without a pack.
    fn did_you_mean(&self) -> Vec<qamus_core::Suggestion> {
        self.dict
            .fuzzy(self.query, self.lang, DID_YOU_MEAN)
            .unwrap_or_default()
    }
}

/// Most "did you mean" spellings shown for a word that was not found.
const DID_YOU_MEAN: usize = 5;

/// Print a result (text or JSON) or the not-found outcome.
fn show<T: Serialize>(
    found: Option<T>,
    ctx: &Ctx,
    output: &Output,
    render: impl FnOnce(&T) -> String,
    r: &Renderer,
) -> anyhow::Result<u8> {
    match found {
        Some(v) if output.json => {
            let mut value = serde_json::to_value(&v)?;
            if let Some(obj) = value.as_object_mut() {
                obj.insert("found".into(), true.into());
            }
            output.print(format!("{}\n", serde_json::to_string_pretty(&value)?))?;
            Ok(FOUND)
        }
        Some(v) => {
            output.print(render(&v))?;
            Ok(FOUND)
        }
        None if output.json => {
            output.print(format!(
                "{}\n",
                not_found_json(ctx.query, &ctx.did_you_mean())
            ))?;
            Ok(NOT_FOUND)
        }
        None => {
            let mut err = anstream::stderr();
            writeln!(err, "{}", r.not_found(ctx.query))?;
            if let Some(line) = r.did_you_mean(&ctx.did_you_mean()) {
                writeln!(err, "{line}")?;
            }
            Ok(NOT_FOUND)
        }
    }
}

fn data(action: DataAction, output: &mut Output) -> anyhow::Result<u8> {
    match action {
        DataAction::Install { name, from } => {
            let source = from
                .as_deref()
                .map_or(InstallSource::Manifest, InstallSource::from_arg);
            let mut p = progress::ProgressLine::new(&name);
            let result = qamus_core::install(&name, source, &mut |pr| p.update(pr));
            p.finish();
            let path = result?;
            let version = Pack::open(&path)
                .ok()
                .and_then(|p| p.meta().get("version").cloned())
                .unwrap_or_default();
            println!("Installed {name} {version} at {}", path.display());
        }
        DataAction::List { json } => {
            output.json = json;
            let packs = qamus_core::list()?;
            if json {
                let v: Vec<_> = packs
                    .iter()
                    .map(|p| {
                        serde_json::json!({
                            "name": p.name, "version": p.version,
                            "size": p.size, "path": p.path,
                        })
                    })
                    .collect();
                output.print(format!(
                    "{}\n",
                    serde_json::to_string_pretty(
                        &serde_json::json!({ "schema": JSON_SCHEMA_VERSION, "packs": v })
                    )?
                ))?;
            } else if packs.is_empty() {
                println!("No data packs installed. Run `qamus data install en-fr`.");
            } else {
                for p in &packs {
                    println!(
                        "{}  {}  {}  {}",
                        p.name,
                        p.version,
                        render::human_bytes(p.size),
                        p.path.display()
                    );
                }
            }
        }
        DataAction::Remove { name } => {
            if qamus_core::remove(&name)? {
                println!("Removed {name}.");
            } else {
                writeln!(anstream::stderr(), "No installed pack named '{name}'.")?;
                return Ok(NOT_FOUND);
            }
        }
    }
    Ok(FOUND)
}

fn about(output: &Output) -> anyhow::Result<u8> {
    let mut packs = Vec::new();
    let mut langs = Vec::new();
    for path in qamus_core::pack::installed() {
        let pack = Pack::open(&path)?;
        langs.extend(pack.languages()?);
        let name = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        packs.push((name, pack.meta().clone()));
    }
    let r = Renderer::new(langs);
    output.print(r.about(
        &packs,
        paths::packs_dir().as_deref(),
        paths::cache_db().as_deref(),
    ))?;
    Ok(FOUND)
}

fn cache(action: CacheAction, output: &Output) -> anyhow::Result<u8> {
    let mut cache = Cache::open_default().context("opening the cache")?;
    let r = Renderer::new(Vec::new());
    match action {
        CacheAction::Stats { json } => {
            let stats = cache.stats(&qamus_core::Ttl::default(), qamus_core::cache::now_unix())?;
            if json {
                println!("{}", serde_json::to_string_pretty(&stats)?);
            } else {
                output.print(r.stats(&stats))?;
            }
        }
        CacheAction::Clear => {
            let report = cache.clear()?;
            println!("Cleared {} cached lookups.", report.lookups);
        }
    }
    Ok(FOUND)
}

fn not_found_json(query: &str, did_you_mean: &[qamus_core::Suggestion]) -> String {
    let mut v =
        serde_json::json!({ "schema": JSON_SCHEMA_VERSION, "found": false, "query": query });
    if !did_you_mean.is_empty() {
        v["did_you_mean"] = did_you_mean
            .iter()
            .map(|s| serde_json::json!({ "word": s.word, "lang": s.lang }))
            .collect();
    }
    v.to_string()
}

/// Errors in --json mode go to stdout as JSON too, so scripts parse one stream.
fn print_json_error(err: &anyhow::Error) {
    let kind = match err.downcast_ref::<Error>() {
        Some(Error::Source(SourceError::Offline { .. })) => "offline",
        Some(Error::Source(SourceError::RateLimited { .. })) => "rate_limited",
        Some(Error::Source(SourceError::Http { .. })) => "http",
        Some(Error::Source(SourceError::Parse { .. })) => "parse",
        Some(Error::NoPack) => "no_pack",
        Some(Error::PackSchema { .. } | Error::PackData(_)) => "pack",
        Some(Error::Install(_) | Error::Checksum { .. }) => "install",
        Some(Error::Audio(_)) => "other",
        Some(_) => "cache",
        None => "other",
    };
    let v = serde_json::json!({
        "schema": JSON_SCHEMA_VERSION,
        "found": false,
        "error": { "kind": kind, "message": render::error_text(err) }
    });
    println!("{v}");
}

#[cfg(test)]
mod tests;
