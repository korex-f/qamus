# qamus · قاموس

A fast, multi-language dictionary for the Linux terminal: **English, French and Arabic**, powered by [Wiktionary](https://en.wiktionary.org).

- Look up definitions with examples, grouped by language and part of speech.
- **English → French/Arabic equivalents**: `qamus translate run`.
- **Arabic is first-class.** Searches ignore diacritics (`كِتَاب` finds `كتاب`), and terminal output is RTL-safe.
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
qamus maison                       # all languages (en, fr, ar)
qamus كِتَاب                        # diacritics are ignored when needed
qamus lookup run -l en -e 1        # English only, 1 example per sense
qamus lookup water -l en -t        # …plus French/Arabic equivalents
qamus translate house --to fr      # English → French (alias: qamus tr)
qamus lookup اسلام --fold          # try letter variants: finds إسلام
qamus lookup maison --json | jq .  # machine-readable
qamus cache stats
qamus cache clear
```

Example:

```text
$ qamus maison
maison

French · Français
  noun
    1. house
  adjective
    1. homemade
       “une grande tarte maison” — a big home-made pie
       “spécialité maison” — speciality of the house
    2. in-house
       “La compagnie a un département de traduction maison.” — The company has an in-house translation department.
    3. first-rate, top-notch
       “une engueulade maison” — a hell of a telling off

Source: en.wiktionary.org (CC BY-SA 4.0) · fetched just now
```

Exit status: `0` found, `1` not found, `2` error (offline, rate limited, …).

Options: `--color auto|always|never` and `--no-bidi`. The second option stops qamus wrapping Arabic in Unicode isolate marks, for terminals that draw them as boxes.

### JSON

`--json` prints a versioned contract (`"schema": 1`) that integrations can rely on. Errors are JSON too when `--json` is set. The full field list is in [CLAUDE.md](CLAUDE.md#the---json-contract).

```sh
qamus lookup كتاب --json | jq -r '.languages[].entries[].senses[].gloss'
```

## Where the data comes from

All dictionary content comes from the English Wiktionary. Definitions use the REST API, and translations come from page source. That has two consequences:

- Definitions are in **English**: `maison` → "house". The French and Arabic entries effectively work as FR→EN and AR→EN.
- Wiktionary content is licensed **CC BY-SA 4.0**. qamus shows the source on every result.

qamus identifies itself with a descriptive User-Agent, caches aggressively (30 days for hits, 1 day for misses), and never retries in a loop.

Offline data packs (Kaikki.org), a TUI, a GTK app and Omarchy/Hyprland/Walker integration are planned; see [ROADMAP.md](ROADMAP.md).

## Cache

Results are stored in `$XDG_CACHE_HOME/qamus/qamus.sqlite3`, which defaults to `~/.cache/qamus/`. Use `qamus cache stats` to inspect it and `qamus cache clear` to wipe it.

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
