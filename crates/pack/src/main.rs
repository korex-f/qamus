use std::path::PathBuf;

use anyhow::Result;
use clap::{Parser, Subcommand};
use qamus_pack::{BuildOptions, build};

#[derive(Parser)]
#[command(
    name = "qamus-pack",
    version,
    about = "Build qamus data packs from Kaikki dumps"
)]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Build an en-fr pack from Kaikki English and French dumps (.jsonl or .jsonl.gz).
    Build {
        /// Kaikki English dump.
        #[arg(long)]
        en: PathBuf,
        /// Kaikki French dump.
        #[arg(long)]
        fr: PathBuf,
        /// Output pack (overwritten).
        #[arg(long)]
        out: PathBuf,
        #[arg(long, default_value = "en-fr")]
        name: String,
        /// Kaikki dump date, recorded in pack_meta.
        #[arg(long, default_value = "dev")]
        version: String,
        /// Skip the experimental collocate heuristic.
        #[arg(long)]
        no_collocates: bool,
        /// Read at most N lines per input.
        #[arg(long)]
        limit: Option<usize>,
        /// Directory with the decompressed Tatoeba exports (run `bunzip2` first):
        /// eng_sentences_detailed.tsv, fra_sentences_detailed.tsv, eng-fra_links.tsv.
        #[arg(long)]
        tatoeba_dir: Option<PathBuf>,
        /// Tatoeba export date, recorded in pack_meta.
        #[arg(long, default_value = "unknown")]
        tatoeba_date: String,
        /// Translation words in more than this fraction of a language's linked
        /// Tatoeba sentences are too frequent to count as match evidence.
        #[arg(long, default_value_t = 0.01)]
        tatoeba_max_df: f64,
        /// Keep every headword (default: only headwords with a translation row).
        #[arg(long)]
        full: bool,
    },
}

fn main() -> Result<()> {
    match Cli::parse().cmd {
        Cmd::Build {
            en,
            fr,
            out,
            name,
            version,
            no_collocates,
            limit,
            tatoeba_dir,
            tatoeba_date,
            tatoeba_max_df,
            full,
        } => {
            let stats = build(&BuildOptions {
                en,
                fr,
                out,
                name,
                version,
                collocates: !no_collocates,
                limit,
                tatoeba_dir,
                tatoeba_date,
                tatoeba_max_df,
                full,
            })?;
            print!("{stats}");
        }
    }
    Ok(())
}
