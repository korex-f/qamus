//! `qamus`: command-line front-end. Parses arguments, calls qamus-core,
//! renders. No lookup logic lives here.

mod render;

use std::ffi::OsString;
use std::io::Write;
use std::process::ExitCode;

use anyhow::Context;
use clap::{Args, CommandFactory, Parser, Subcommand, ValueEnum};
use qamus_core::{
    Cache, Dictionary, Error, JSON_SCHEMA_VERSION, LangCode, LookupOptions, SourceError,
    WiktionarySource, default_langs,
};

use render::Renderer;

const EXAMPLES: &str = "\
Examples:
  qamus maison                  look up a word
  qamus élève                   accents are optional: 'eleve' also works
  qamus lookup run -l en        English entries only
  qamus lookup maison --json    stable JSON for scripts (schema 1)

Exit status: 0 found, 1 not found, 2 error.";

#[derive(Parser)]
#[command(
    name = "qamus",
    version,
    about = "English–French dictionary for the terminal (data: Wiktionary)",
    after_help = EXAMPLES
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,

    #[command(flatten)]
    global: GlobalArgs,
}

#[derive(Args)]
struct GlobalArgs {
    /// When to use colors.
    #[arg(long, value_enum, default_value_t = ColorWhen::Auto, global = true)]
    color: ColorWhen,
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

    /// Languages to show, comma-separated language codes.
    #[arg(
        short,
        long = "lang",
        value_name = "LANGS",
        value_delimiter = ',',
        default_values_t = default_langs()
    )]
    langs: Vec<LangCode>,

    /// Examples per sense in pretty output (JSON always has all).
    #[arg(short, long, value_name = "N", default_value_t = 2)]
    examples: usize,

    #[command(flatten)]
    common: CommonArgs,
}

#[derive(Args, Default)]
struct CommonArgs {
    /// Print the stable JSON contract instead of formatted text.
    #[arg(long)]
    json: bool,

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

fn normalized_env_args() -> Vec<OsString> {
    let mut args = std::env::args_os();
    let mut out: Vec<OsString> = args.next().into_iter().collect();
    out.extend(normalize_args(args.collect(), &subcommand_names()));
    out
}

/// Makes `qamus <word>` shorthand for `qamus lookup <word>` regardless of
/// where global flags sit. `args` excludes the program name. The first
/// argument that is not a global flag (or its value) decides: if it is not a
/// subcommand, help or version flag, `lookup` is inserted before it.
fn normalize_args(mut args: Vec<OsString>, subcommands: &[String]) -> Vec<OsString> {
    let mut i = 0;
    while i < args.len() {
        let a = args[i].to_string_lossy();
        if a == "--color" {
            i += 2;
        } else if a.starts_with("--color=") {
            i += 1;
        } else {
            let known = matches!(&*a, "-h" | "--help" | "-V" | "--version")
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

fn main() -> ExitCode {
    let cli = Cli::parse_from(normalized_env_args());
    match cli.global.color {
        ColorWhen::Auto => {}
        ColorWhen::Always => anstream::ColorChoice::Always.write_global(),
        ColorWhen::Never => anstream::ColorChoice::Never.write_global(),
    }
    let renderer = Renderer;

    let (json, result) = match cli.command {
        Some(Command::Lookup(args)) => (args.common.json, lookup(args, &renderer)),
        Some(Command::Cache { action }) => (false, cache(action, &renderer)),
        None => {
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

fn open_dictionary(langs: &[LangCode]) -> anyhow::Result<Dictionary> {
    let cache = Cache::open_default().context("opening the cache")?;
    Ok(Dictionary::new(
        cache,
        vec![Box::new(WiktionarySource::new(langs.to_vec()))],
    ))
}

fn lookup(args: LookupArgs, r: &Renderer) -> anyhow::Result<u8> {
    let query = args.words.join(" ");
    let opts = LookupOptions {
        langs: args.langs.clone(),
        refresh: args.common.refresh,
    };
    let mut dict = open_dictionary(&args.langs)?;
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
            writeln!(anstream::stderr(), "{}", r.not_found(&query, &args.langs))?;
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
            let report = cache.clear()?;
            writeln!(out, "Cleared {} cached lookups.", report.lookups)?;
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

#[cfg(test)]
mod tests {
    use super::*;

    fn run(args: &[&str]) -> Vec<String> {
        let subs: Vec<String> = ["help", "lookup", "cache"].map(String::from).into();
        normalize_args(args.iter().map(OsString::from).collect(), &subs)
            .into_iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn global_flag_before_subcommand() {
        assert_eq!(
            run(&["--color", "never", "cache", "stats"]),
            ["--color", "never", "cache", "stats"]
        );
        assert_eq!(
            run(&["--color=always", "cache", "clear"]),
            ["--color=always", "cache", "clear"]
        );
    }

    #[test]
    fn shorthand_inserts_lookup() {
        assert_eq!(run(&["maison"]), ["lookup", "maison"]);
        assert_eq!(run(&["ice", "cream"]), ["lookup", "ice", "cream"]);
        assert_eq!(
            run(&["--color=never", "maison", "-l", "fr"]),
            ["--color=never", "lookup", "maison", "-l", "fr"]
        );
        assert_eq!(
            run(&["--color", "never", "élève"]),
            ["--color", "never", "lookup", "élève"]
        );
    }

    #[test]
    fn empty_and_help_untouched() {
        assert!(run(&[]).is_empty());
        assert_eq!(run(&["--help"]), ["--help"]);
        assert_eq!(run(&["--color", "never", "-V"]), ["--color", "never", "-V"]);
    }

    #[test]
    fn explicit_lookup_keeps_colliding_word() {
        assert_eq!(run(&["lookup", "cache"]), ["lookup", "cache"]);
    }
}
