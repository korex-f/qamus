//! `qamus`: command-line front-end. Parses arguments, calls qamus-core,
//! renders. No lookup logic lives here.

mod render;

use std::io::Write;
use std::process::ExitCode;

use anyhow::Context;
use clap::{Args, Parser, Subcommand, ValueEnum};
use qamus_core::{
    Cache, Dictionary, Error, JSON_SCHEMA_VERSION, Lang, LookupOptions, SourceError,
    TranslateOptions, WiktionarySource,
};

use render::Renderer;

const EXAMPLES: &str = "\
Examples:
  qamus maison                  look up a word in every language
  qamus كِتَاب                     diacritics are ignored when needed
  qamus lookup run -l en -t     English only, with French/Arabic equivalents
  qamus translate house --to fr English → French
  qamus lookup maison --json    stable JSON for scripts (schema 1)

Exit status: 0 found, 1 not found, 2 error.";

#[derive(Parser)]
#[command(
    name = "qamus",
    version,
    about = "English · French · Arabic dictionary for the terminal (data: Wiktionary)",
    args_conflicts_with_subcommands = true,
    after_help = EXAMPLES
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,

    /// `qamus <word>` is shorthand for `qamus lookup <word>`.
    #[command(flatten)]
    lookup: LookupArgs,

    #[command(flatten)]
    global: GlobalArgs,
}

#[derive(Args)]
struct GlobalArgs {
    /// When to use colors.
    #[arg(long, value_enum, default_value_t = ColorWhen::Auto, global = true)]
    color: ColorWhen,

    /// Don't wrap Arabic text in Unicode bidi isolates (for terminals that draw them as boxes).
    #[arg(long, global = true)]
    no_bidi: bool,
}

#[derive(Clone, Copy, ValueEnum)]
enum ColorWhen {
    Auto,
    Always,
    Never,
}

#[derive(Subcommand)]
enum Command {
    /// Look up definitions of a word.
    Lookup(LookupArgs),
    /// English word → French/Arabic equivalents.
    #[command(visible_alias = "tr")]
    Translate(TranslateArgs),
    /// Inspect or clear the local cache.
    Cache {
        #[command(subcommand)]
        action: CacheAction,
    },
}

#[derive(Args, Default)]
struct LookupArgs {
    /// Word or phrase to look up.
    #[arg(value_name = "WORD")]
    words: Vec<String>,

    /// Languages to show, comma-separated.
    #[arg(
        short,
        long = "lang",
        value_name = "LANGS",
        value_delimiter = ',',
        default_value = "en,fr,ar"
    )]
    langs: Vec<Lang>,

    /// Also show French/Arabic equivalents of the English word.
    #[arg(short = 't', long)]
    translations: bool,

    /// Target languages for --translations.
    #[arg(
        long,
        value_name = "LANGS",
        value_delimiter = ',',
        default_value = "fr,ar"
    )]
    to: Vec<Lang>,

    /// Examples per sense in pretty output (JSON always has all).
    #[arg(short, long, value_name = "N", default_value_t = 2)]
    examples: usize,

    #[command(flatten)]
    common: CommonArgs,
}

#[derive(Args)]
struct TranslateArgs {
    /// English word or phrase.
    #[arg(value_name = "WORD", required = true)]
    words: Vec<String>,

    /// Target languages, comma-separated.
    #[arg(
        long,
        value_name = "LANGS",
        value_delimiter = ',',
        default_value = "fr,ar"
    )]
    to: Vec<Lang>,

    #[command(flatten)]
    common: CommonArgs,
}

#[derive(Args, Default)]
struct CommonArgs {
    /// Print the stable JSON contract instead of formatted text.
    #[arg(long)]
    json: bool,

    /// Also fold Arabic letter variants (أ/إ/آ→ا, ى→ي, ة→ه) when searching.
    #[arg(long)]
    fold: bool,

    /// Ignore the cache and refetch.
    #[arg(long)]
    refresh: bool,
}

#[derive(Subcommand)]
enum CacheAction {
    /// Show cache location, size and contents.
    Stats {
        #[arg(long)]
        json: bool,
    },
    /// Delete all cached online data (installed offline data is kept).
    Clear,
}

const FOUND: u8 = 0;
const NOT_FOUND: u8 = 1;
const FAILURE: u8 = 2;

fn main() -> ExitCode {
    let cli = Cli::parse();
    match cli.global.color {
        ColorWhen::Auto => {}
        ColorWhen::Always => anstream::ColorChoice::Always.write_global(),
        ColorWhen::Never => anstream::ColorChoice::Never.write_global(),
    }
    let renderer = Renderer {
        bidi: !cli.global.no_bidi,
    };

    let (json, result) = match cli.command {
        Some(Command::Lookup(args)) => (args.common.json, lookup(args, &renderer)),
        Some(Command::Translate(args)) => (args.common.json, translate(args, &renderer)),
        Some(Command::Cache { action }) => (false, cache(action, &renderer)),
        None if !cli.lookup.words.is_empty() => {
            (cli.lookup.common.json, lookup(cli.lookup, &renderer))
        }
        None => {
            use clap::CommandFactory;
            let _ = Cli::command().print_help();
            return ExitCode::from(FAILURE);
        }
    };

    match result {
        Ok(code) => ExitCode::from(code),
        // `qamus run | head`: the reader went away; not an error.
        Err(err) if is_broken_pipe(&err) => ExitCode::from(FOUND),
        Err(err) => {
            if json {
                print_json_error(&err);
            } else {
                let _ = writeln!(anstream::stderr(), "{}", render::error(&err));
            }
            ExitCode::from(FAILURE)
        }
    }
}

fn is_broken_pipe(err: &anyhow::Error) -> bool {
    err.chain().any(|e| {
        e.downcast_ref::<std::io::Error>()
            .is_some_and(|io| io.kind() == std::io::ErrorKind::BrokenPipe)
    })
}

fn open_dictionary() -> anyhow::Result<Dictionary> {
    let cache = Cache::open_default().context("opening the cache")?;
    Ok(Dictionary::new(
        cache,
        vec![Box::new(WiktionarySource::new())],
    ))
}

fn lookup(args: LookupArgs, r: &Renderer) -> anyhow::Result<u8> {
    let query = args.words.join(" ");
    let opts = LookupOptions {
        langs: args.langs.clone(),
        fold: args.common.fold,
        refresh: args.common.refresh,
        translations: args.translations.then(|| args.to.clone()),
    };
    let mut dict = open_dictionary()?;
    let result = dict.lookup(&query, &opts)?;
    let mut out = anstream::stdout().lock();
    match result {
        Some(res) if args.common.json => {
            writeln!(out, "{}", serde_json::to_string_pretty(&res)?)?;
            Ok(FOUND)
        }
        Some(res) => {
            write!(out, "{}", r.lookup(&res, args.examples))?;
            Ok(FOUND)
        }
        None if args.common.json => {
            writeln!(out, "{}", not_found_json(&query))?;
            Ok(NOT_FOUND)
        }
        None => {
            let langs: Vec<&str> = args.langs.iter().map(|l| l.name()).collect();
            writeln!(
                anstream::stderr(),
                "{}",
                r.not_found(&query, &langs.join(", "), args.common.fold)
            )?;
            Ok(NOT_FOUND)
        }
    }
}

fn translate(args: TranslateArgs, r: &Renderer) -> anyhow::Result<u8> {
    let query = args.words.join(" ");
    let opts = TranslateOptions {
        targets: args.to.clone(),
        fold: args.common.fold,
        refresh: args.common.refresh,
    };
    let mut dict = open_dictionary()?;
    let result = dict.translate(&query, &opts)?;
    let mut out = anstream::stdout().lock();
    match result {
        Some(res) if args.common.json => {
            writeln!(out, "{}", serde_json::to_string_pretty(&res)?)?;
            Ok(FOUND)
        }
        Some(res) => {
            write!(out, "{}", r.translate(&res))?;
            Ok(FOUND)
        }
        None if args.common.json => {
            writeln!(out, "{}", not_found_json(&query))?;
            Ok(NOT_FOUND)
        }
        None => {
            let langs: Vec<&str> = args.to.iter().map(|l| l.name()).collect();
            writeln!(
                anstream::stderr(),
                "{}",
                r.no_translations(&query, &langs.join(", "))
            )?;
            Ok(NOT_FOUND)
        }
    }
}

fn cache(action: CacheAction, r: &Renderer) -> anyhow::Result<u8> {
    let mut cache = Cache::open_default().context("opening the cache")?;
    let mut out = anstream::stdout().lock();
    match action {
        CacheAction::Stats { json } => {
            let stats = cache.stats(&qamus_core::Ttl::default(), qamus_core::cache::now_unix())?;
            if json {
                writeln!(out, "{}", serde_json::to_string_pretty(&stats)?)?;
            } else {
                write!(out, "{}", r.stats(&stats))?;
            }
        }
        CacheAction::Clear => {
            let report = cache.clear_online()?;
            writeln!(
                out,
                "Cleared {} cached lookups ({} entries). Offline data, if any, was kept.",
                report.lookups, report.entries
            )?;
        }
    }
    Ok(FOUND)
}

fn not_found_json(query: &str) -> String {
    serde_json::json!({ "schema": JSON_SCHEMA_VERSION, "found": false, "query": query }).to_string()
}

/// Errors in --json mode go to stdout as JSON too, so scripts parse one stream.
fn print_json_error(err: &anyhow::Error) {
    let kind = match err.downcast_ref::<Error>() {
        Some(Error::Source(SourceError::Offline { .. })) => "offline",
        Some(Error::Source(SourceError::RateLimited { .. })) => "rate_limited",
        Some(Error::Source(SourceError::Http { .. })) => "http",
        Some(Error::Source(SourceError::Parse { .. })) => "parse",
        Some(_) => "cache",
        None => "other",
    };
    let v = serde_json::json!({
        "schema": JSON_SCHEMA_VERSION,
        "found": false,
        "error": { "kind": kind, "message": format!("{err:#}") }
    });
    println!("{v}");
}
