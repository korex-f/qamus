# qamus

A fast English–French dictionary for the Linux terminal, powered by [Wiktionary](https://en.wiktionary.org).

- Look up definitions with examples, grouped by language and part of speech.
- Searches ignore accents and case when needed (`eleve` finds `élève`).
- Results are cached locally in SQLite, so repeat lookups are instant and recent words still work offline.
- Stable `--json` output for scripts, launchers and desktop integrations.

## Install

**Arch Linux (AUR)**, once published:

```sh
yay -S qamus
```

**From source** (Rust ≥ 1.85):

```sh
cargo install --locked --path crates/cli
```

## Usage

```sh
qamus run                 # overview: definition, synonyms, translation
qamus run --fr            # full English → French entry (--en, --<code>)
qamus courir --en         # French → English
qamus run --def           # full monolingual definition
qamus course -l fr        # only the French headword
qamus run --json | jq .   # machine-readable (schema 2)
qamus data install en-fr  # offline data pack (translations, examples)
qamus --about             # licences and data credits
qamus cache stats
```

Without a data pack, `qamus <word>` shows the English Wiktionary definition (online) and explains how to install the pack. Output goes through `$PAGER` (default `less -FRX`) on a terminal; use `--no-pager` to disable.

Exit status: `0` found, `1` not found, `2` error (offline, rate limited, …).

Options: `--color auto|always|never`, `--no-pager`, `--json`, `--refresh`.

### JSON

`--json` prints a versioned contract (`"schema": 2`) that integrations can rely on. Errors are JSON too when `--json` is set. The field list is in [CLAUDE.md](CLAUDE.md#json-contract-v2).

## Where the data comes from

All dictionary content comes from the English Wiktionary. Definitions use the REST API. That has two consequences:

- Definitions are in **English**: `maison` → "house". The French entries effectively work as FR→EN.
- Wiktionary content is licensed **CC BY-SA 4.0**. qamus shows the source on every result.

qamus identifies itself with a descriptive User-Agent, caches aggressively (30 days for hits, 1 day for misses), and never retries in a loop.

Offline data packs (Kaikki.org), a TUI, a GTK app and Omarchy/Hyprland/Walker integration are planned; see [ROADMAP.md](ROADMAP.md).

## Cache

Results are stored in `$XDG_CACHE_HOME/qamus/cache.sqlite3`, which defaults to `~/.cache/qamus/`. Use `qamus cache stats` to inspect it and `qamus cache clear` to wipe it.

## Development

```sh
cargo test --workspace                               # offline, fixture-based
cargo test -p qamus-core --test live -- --ignored    # hits Wiktionary
cargo clippy --workspace --all-targets -- -D warnings
```

The architecture, schema and conventions are described in [CLAUDE.md](CLAUDE.md).

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT), at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in this work, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.
