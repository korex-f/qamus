# qamus: notes for contributors and coding agents

qamus (قاموس, "dictionary") is a multi-language (English, French, Arabic) dictionary for Linux, written in Rust. It ships as distro packages (AUR first). Desktop integrations such as Omarchy, Hyprland and Walker are an optional add-on. See ROADMAP.md for the phases.

## Architecture

```
crates/core   qamus-core (lib)   all logic: sources, cache, normalization, models
crates/cli    qamus (bin)        argument parsing + rendering only
crates/gtk    qamus-gtk (bin)    LATER (Phase 4)
integrations/                    LATER (Phase 3): Walker/Elephant provider, Hyprland bind
packaging/aur/<pkg>/             PKGBUILDs (qamus now; -bin, -gtk, -omarchy later)
```

**Rule: no lookup logic in front-ends.** Every UI calls `qamus_core::Dictionary` (`lookup`, `translate`) and renders the result. Normalization, fallback order, caching, language filtering and translation filtering all live in core. If a front-end needs something, add it to core.

Data flow for `Dictionary::lookup(query, opts)`:

1. `dictionary::candidates()` produces the titles to try, in order: exact → tashkeel/tatweel stripped → lowercased → Arabic-folded (only with `--fold`). Duplicates are dropped.
2. For each candidate, each `Source` is tried. Online sources go through the cache first (`fetch()`):
   - a fresh row is served as is;
   - otherwise the source is fetched and the result stored, including not-found results (negative cache);
   - if the source is unreachable or rate limited and a stale row exists, the stale row is served with `stale: true`.
3. The first candidate whose entries include a requested language wins. The result records `resolved` and `match`, so UIs can say "searched without diacritics".

`translate()` works the same way, using the source's translation tables.

### Sources (`core/src/source/`)

- The `Source` trait has `id`, `kind` (Online/Offline), `lookup(title)`, and optionally `translations(title)`. The Wiktionary REST source and the future Kaikki offline source both implement it.
- `wiktionary.rs`:
  - Definitions come from `GET https://en.wiktionary.org/api/rest_v1/page/definition/{title}`. The response is JSON keyed by language code; only `en`/`fr`/`ar` are read. The `other` bucket (dialects etc.) is ignored. 404 means not found.
  - Translations come from the action API's page wikitext, parsed in `wikitext.rs`. That covers `{{trans-top}}`/`{{t+|fr|…}}` blocks, `{{trans-see}}` pointers, and `{{see translation subpage|POS}}`, which makes the source fetch `{title}/translations`.
- Known upstream limits:
  - The REST API drops usage labels ("transitive" arrives as an empty span).
  - All glosses are English, because this is en.wiktionary.
  - Reverse FR/AR → EN goes through the `translations_rev` index once Kaikki data lands.
- HTTP: `ureq`, blocking.
  - **Every request must send `wiktionary::USER_AGENT`** (Wikimedia policy: descriptive, with a contact URL).
  - Timeouts are 5s to connect and 15s total.
  - 429 (or 503 with Retry-After) maps to `RateLimited`, and network failures map to `Offline`. There is no automatic retry loop.

### Arabic

- `normalize.rs`:
  - `strip_arabic_marks` removes U+064B–U+0652, U+0670 and tatweel U+0640.
  - `fold_arabic` (أ/إ/آ/ٱ→ا, ى→ي, ة→ه) and `fold_variants` are **opt-in only** (`--fold`), because they can change meaning. `fold_variants` expands a folded query back into plausible canonical spellings (initial ا→أ/إ/آ, final ه→ة, final ي→ى, at most 8), because online titles keep the canonical letters.
  - `search_key` = cleaned + stripped + lowercase. It is used for every `*_norm` column.
- `bidi.rs::isolate_rtl` wraps Arabic runs in FSI/PDI for plain-text UIs (CLI, TUI). GUIs must not use it, because toolkits do their own bidi.

## Cache schema

The file is `$XDG_CACHE_HOME/qamus/qamus.sqlite3` (default `~/.cache/qamus/`). The schema is in `crates/core/migrations/NNNN_*.sql`, which `cache.rs` embeds and applies in order. `PRAGMA user_version` records the last migration applied. **Never edit a shipped migration: add a new file and append it to `MIGRATIONS`.**

| table | holds |
|---|---|
| `sources` | One row per provider/dataset: `wiktionary`, `wiktionary/translations`, later `kaikki-fr`. `kind` is `online` (TTL cache) or `offline` (installed pack). |
| `entries` | word × lang × POS (× etymology). `word` is the upstream title; `word_norm = search_key(word)` is indexed with `lang`. |
| `senses` | A sense tree (`parent_id`) holding REST sub-senses and Kaikki nested glosses. `tags` is a JSON array. |
| `examples` | Per sense, with an optional English `translation`. |
| `translations` | Hang off an English `entries` row, ordered by `group_ord`/`ord`. `sense_hint` is the trans-top gloss. `target_word_norm` is indexed for reverse lookups. A `target_lang='en'` row with tags `["see"]` is a `{{trans-see}}` pointer. |
| `lookups` | Online bookkeeping per (source, exact title): `found`/`not_found` + `fetched_at`. This is where the TTL lives (found 30 days, not found 1 day). |

Why it looks like this:

- **Kaikki-ready.** entry → sense → example → translation mirrors a wiktextract JSONL line (`word`, `lang_code`, `pos`, `etymology_number`, `senses[].glosses/tags/examples`, `translations[]`). An importer is therefore a straight row mapping into the same tables, and `extra` (JSON) holds forms/sounds without a migration. Both sources are read the same way.
- **Provenance per row.**
  - `cache clear` deletes `sources WHERE kind='online'`, which cascades to everything else and leaves installed packs untouched.
  - Uninstalling a pack is one cascading delete.
  - A refresh is one transaction: delete that source's `entries` for the title, insert the new rows, upsert `lookups`.
- **Translations are stored per English entry, not per pair.** So "run (verb) → courir" is natural, and the reverse direction is just an index (`translations_rev`) rather than duplicated rows.
- **Diacritic-insensitive search is a property of the data** (`word_norm`), not only of the online fallback. Offline packs get it for free.
- **Later:** FTS5/prefix search for TUI/GTK autocomplete will be a new migration.

## The `--json` contract

`--json` output is what Walker and Hyprland scripts consume. The serde derives in `core/src/model.rs` **are** the contract.

- Top level: `schema` (currently 1), `found`, `query`, `resolved`, `match` (`exact|diacritics_stripped|lowercased|folded`), `source`, `cached`, `stale` and `fetched_at`.
- Lookup results add `languages[{code,name,entries[{pos,pos_label,senses[{gloss,tags?,examples?,subsenses?}]}]}]` and optionally `translations`.
- Translate results add `targets` and `groups[{pos,pos_label,sense,translations[{lang,word,alt?,roman?,gender?}],see?}]`.
- Not found: `{"schema":1,"found":false,"query":…}`, exit 1.
- Errors: `{"schema":1,"found":false,"error":{"kind":"offline|rate_limited|http|parse|cache|other","message":…}}`, exit 2.

**Adding an optional field is fine. Renaming, removing or retyping a field requires bumping `JSON_SCHEMA_VERSION`** and noting it in the README.

## Conventions

- Rust 2024 edition, MSRV 1.85, `unsafe_code = "forbid"`.
- CI runs `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace`.
- Errors: `thiserror` in core (`qamus_core::Error`, `SourceError`), `anyhow` only in binaries.
- Dependencies are lean on purpose. Justify any new crate in the PR or commit message. HTML stripping, XDG paths and migrations are hand-written for that reason.
- **Tests never touch the network.**
  - Parsers are pure functions tested against `crates/core/tests/fixtures/`.
  - `Dictionary` is tested with an in-memory cache and a mock `Source`.
  - The single live test is `#[ignore]`d: `cargo test -p qamus-core --test live -- --ignored`.
- Commits: small and focused, conventional style (`feat(core): …`, `fix(cli): …`, `docs: …`, `build(aur): …`).

### Fixtures

Refresh fixtures from the live API, and re-run the tests to see what changed upstream:

```sh
UA='qamus-fixtures (https://github.com/korex-f/qamus)'
cd crates/core/tests/fixtures
curl -sA "$UA" https://en.wiktionary.org/api/rest_v1/page/definition/maison -o rest_maison.json
curl -sA "$UA" "https://en.wiktionary.org/w/api.php?action=query&format=json&formatversion=2&prop=revisions&rvprop=content&rvslots=main&redirects=1&titles=run%2Ftranslations" -o wikitext_run_translations.json
```
